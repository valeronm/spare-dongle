use std::io::Read;
use std::sync::OnceLock;

use anyhow::{Context, Result, anyhow};

use crate::protocol::ZephyrBoard;

mod stream {
    include!(concat!(env!("OUT_DIR"), "/images.rs"));
}

/// The stream this build carries, decoded on first use; `None` in a build without one.
pub fn embedded() -> Result<Option<&'static Images>> {
    static DECODED: OnceLock<Result<Option<Images>, String>> = OnceLock::new();
    DECODED
        .get_or_init(|| {
            stream::STREAM
                .map(Images::decode)
                .transpose()
                .map_err(|e| format!("{e:#}"))
        })
        .as_ref()
        .map(Option::as_ref)
        .map_err(|e| anyhow!("{e}"))
}

pub struct Images {
    files: Vec<(String, Vec<u8>)>,
}

/// Stays behind the crate's version through releases that leave the firmware unchanged.
pub const FIRMWARE_VERSION: &str = include_str!("../../FIRMWARE_VERSION").trim_ascii();

fn firmware_name(board: &ZephyrBoard) -> String {
    format!("{}-firmware-{FIRMWARE_VERSION}-{board}.uf2", crate::TOOL)
}

impl Images {
    pub fn decode(stream: &[u8]) -> Result<Images> {
        let mut tar = Vec::new();
        lzma_rs::xz_decompress(&mut &stream[..], &mut tar)
            .map_err(|e| anyhow!("the image stream does not decode: {e}"))?;
        let mut files = Vec::new();
        for entry in tar::Archive::new(&tar[..])
            .entries()
            .context("reading the image stream")?
        {
            let mut entry = entry.context("reading the image stream")?;
            let name = entry
                .path()
                .context("reading a name in the image stream")?
                .to_string_lossy()
                .into_owned();
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .with_context(|| format!("reading {name} from the image stream"))?;
            files.push((name, bytes));
        }
        Ok(Images { files })
    }

    pub(crate) fn file(&self, name: &str) -> Option<(&str, &[u8])> {
        self.files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(n, b)| (n.as_str(), b.as_slice()))
    }

    pub fn firmware(&self, board: &ZephyrBoard) -> Option<(&str, &[u8])> {
        self.file(&firmware_name(board))
    }

    pub fn bootloader_update(&self, board: &ZephyrBoard) -> Option<&[u8]> {
        crate::bootloader::update_file(board)
            .and_then(|name| self.file(name))
            .map(|(_, bytes)| bytes)
    }

    #[cfg(test)]
    pub fn check(&self) -> Result<()> {
        use crate::words::version;
        use crate::{board, bootloader, uf2};
        use anyhow::ensure;

        let firmware: Vec<String> = board::known().map(firmware_name).collect();
        for (board, name) in board::known().zip(&firmware) {
            let (_, bytes) = self
                .file(name)
                .with_context(|| format!("the image stream has no firmware for {board}"))?;
            let image = uf2::image(bytes)
                .with_context(|| format!("{name} in the image stream is not usable firmware"))?;
            let release = image
                .built()
                .with_context(|| format!("{name} in the image stream holds no identity record"))?;
            let shipped = version(release.version);
            ensure!(
                shipped == FIRMWARE_VERSION && release.board == *board,
                "{name} in the image stream holds {} {shipped}",
                release.board
            );
        }
        bootloader::check_pinned(
            self.files
                .iter()
                .filter(|(n, _)| !firmware.contains(n))
                .map(|(n, b)| (n.as_str(), b.as_slice())),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{HOLYIOT, PRO_MICRO, SUPER52840, ZephyrBoard};
    use crate::uf2::{NRF52840_FAMILY, testing::block};

    fn stream(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        for (name, bytes) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, name, *bytes).unwrap();
        }
        let tar = tar.into_inner().unwrap();
        let mut xz = Vec::new();
        lzma_rs::xz_compress(&mut &tar[..], &mut xz).unwrap();
        xz
    }

    fn firmware_name(board: &ZephyrBoard) -> String {
        format!("spare-dongle-firmware-{FIRMWARE_VERSION}-{board}.uf2")
    }

    fn firmware(payload: &[u8]) -> Vec<u8> {
        payload
            .chunks(256)
            .enumerate()
            .flat_map(|(i, c)| block(0x26000 + 256 * i as u32, c, NRF52840_FAMILY))
            .collect()
    }

    fn firmware_stating(version: [u8; 3], board: &ZephyrBoard) -> Vec<u8> {
        firmware(&crate::uf2::tests::identity_payload(
            version,
            board.as_str().as_bytes(),
        ))
    }

    fn shipped_version() -> [u8; 3] {
        crate::words::read_version(FIRMWARE_VERSION).unwrap()
    }

    #[test]
    fn a_stream_gives_back_every_file_byte_for_byte() {
        let fw = firmware(&[0xee; 256]);
        let update = b"an update".to_vec();
        let name = firmware_name(&SUPER52840);
        let images = Images::decode(&stream(&[
            (&name, &fw),
            (
                "update-supermini_nrf52840_bootloader-0.11.0-spare.1_nosd.uf2",
                &update,
            ),
        ]))
        .unwrap();
        assert_eq!(images.firmware(&SUPER52840), Some((name.as_str(), &fw[..])));
        assert_eq!(images.bootloader_update(&SUPER52840), Some(&update[..]));
        assert_eq!(images.firmware(&PRO_MICRO), None);
    }

    #[test]
    fn a_firmware_is_found_by_board_and_the_firmware_version() {
        let fw = firmware(&[0xee; 256]);
        let images = Images::decode(&stream(&[(
            "spare-dongle-firmware-0.0.1-super52840.uf2",
            &fw,
        )]))
        .unwrap();
        assert_eq!(images.firmware(&SUPER52840), None);
    }

    #[test]
    fn a_bundle_without_a_boards_firmware_is_refused() {
        let (a, b) = (firmware_name(&PRO_MICRO), firmware_name(&SUPER52840));
        let (fa, fb) = (
            firmware_stating(shipped_version(), &PRO_MICRO),
            firmware_stating(shipped_version(), &SUPER52840),
        );
        let err = Images::decode(&stream(&[(&a, &fa), (&b, &fb)]))
            .unwrap()
            .check()
            .unwrap_err()
            .to_string();
        assert!(err.contains("holyiot_nrf52840_usb"), "{err}");
    }

    #[test]
    fn a_bundle_with_firmware_of_another_version_is_refused() {
        let names = [&PRO_MICRO, &SUPER52840, &HOLYIOT].map(firmware_name);
        let err = Images::decode(&stream(&[
            (&names[0], &firmware_stating(shipped_version(), &PRO_MICRO)),
            (&names[1], &firmware_stating(shipped_version(), &SUPER52840)),
            (&names[2], &firmware_stating([1, 2, 3], &HOLYIOT)),
        ]))
        .unwrap()
        .check()
        .unwrap_err()
        .to_string();
        assert!(err.contains("1.2.3"), "{err}");
    }

    #[test]
    #[ignore = "needs a build given SPARE_DONGLE_IMAGES"]
    fn the_embedded_images_are_complete() {
        let images = embedded().unwrap().expect("this build carries no images");
        images.check().unwrap();
    }

    #[test]
    fn a_bundle_with_firmware_stating_no_release_is_refused() {
        let names = [&PRO_MICRO, &SUPER52840, &HOLYIOT].map(firmware_name);
        let err = Images::decode(&stream(&[
            (&names[0], &firmware_stating(shipped_version(), &PRO_MICRO)),
            (&names[1], &firmware(&[0xee; 256])),
            (&names[2], &firmware_stating(shipped_version(), &HOLYIOT)),
        ]))
        .unwrap()
        .check()
        .unwrap_err()
        .to_string();
        assert!(err.contains(&names[1]), "{err}");
    }

    #[test]
    fn a_stream_that_is_not_xz_is_refused() {
        assert!(Images::decode(b"not xz").is_err());
    }
}
