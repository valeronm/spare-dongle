use anyhow::{Context, Result, bail, ensure};

use crate::board;
use crate::protocol::{Loader, ZephyrBoard};
use diagwire::BUILD_ID_LEN;

const BLOCK: usize = 512;
const PAYLOAD_MAX: usize = 476;
const MAGIC_START0: u32 = 0x0A32_4655;
const MAGIC_START1: u32 = 0x9E5D_5157;
const MAGIC_END: u32 = 0x0AB1_6F30;
const FLAG_FAMILY_ID: u32 = 0x2000;
/// The image a `.uf2` file holds, checked to be one gap-free nRF52840 range starting where
/// `loader` puts an application. The last block's padding stays in the image, since UF2 does not
/// mark it.
#[derive(Debug)]
pub struct Image {
    pub loader: Loader,
    pub bytes: Vec<u8>,
    /// The start of the linker's build ID, in images from 0.12.0 on.
    pub build_id: Option<[u8; BUILD_ID_LEN]>,
    /// What the image's identity record states, in images from after 0.12.0.
    built: Option<Release>,
}

/// A firmware release as an image states it, or as its release file name does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: [u8; 3],
    pub board: ZephyrBoard,
}

impl Image {
    #[cfg(test)]
    pub fn built(&self) -> Option<&Release> {
        self.built.as_ref()
    }

    pub fn release(&self, file_name: &str) -> Option<Release> {
        self.built.clone().or_else(|| named_release(file_name))
    }
}

/// `spare-dongle-0.12.0-promicro_nrf52840.uf2`, as the release names its images.
fn named_release(file_name: &str) -> Option<Release> {
    let rest = file_name
        .strip_prefix(env!("CARGO_PKG_NAME"))?
        .strip_prefix('-')?
        .strip_suffix(".uf2")?;
    let (version, board) = rest.split_once('-')?;
    let parts: Vec<u8> = version
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let version = <[u8; 3]>::try_from(parts).ok()?;
    Some(Release {
        version,
        board: crate::protocol::zephyr_board(board.as_bytes())?,
    })
}

pub const NRF52840_FAMILY: u32 = 0xADA5_2840;

pub struct Block<'a> {
    pub addr: u32,
    pub family: Option<u32>,
    pub data: &'a [u8],
}

pub fn blocks(file: &[u8]) -> Result<Vec<Block<'_>>> {
    ensure!(
        !file.is_empty() && file.len().is_multiple_of(BLOCK),
        "not a UF2 file: its size is not a whole number of 512-byte blocks"
    );
    let mut blocks = Vec::new();
    for (i, block) in file.as_chunks::<BLOCK>().0.iter().enumerate() {
        let word = |at: usize| u32::from_le_bytes(block[at..at + 4].try_into().unwrap());
        ensure!(
            word(0) == MAGIC_START0 && word(4) == MAGIC_START1 && word(508) == MAGIC_END,
            "not a UF2 file: block {i} lacks the UF2 markers"
        );
        let (addr, size) = (word(12), word(16) as usize);
        ensure!(
            size <= PAYLOAD_MAX,
            "not a UF2 file: block {i} claims {size} bytes"
        );
        blocks.push(Block {
            addr,
            family: (word(8) & FLAG_FAMILY_ID != 0).then(|| word(28)),
            data: &block[32..32 + size],
        });
    }
    Ok(blocks)
}

pub fn family_name(family: Option<u32>) -> String {
    family.map_or_else(|| "none".into(), |f| format!("{f:#x}"))
}

pub fn image(file: &[u8]) -> Result<Image> {
    let blocks = blocks(file)?;
    for (i, b) in blocks.iter().enumerate() {
        ensure!(
            b.family == Some(NRF52840_FAMILY),
            "the firmware is not for the nRF52840 (block {i} has family {})",
            family_name(b.family)
        );
    }
    let start = blocks[0].addr;
    let loader = board::loader_at(start).with_context(|| {
        let starts: Vec<_> = Loader::ALL
            .iter()
            .map(|&l| format!("{:#x} for {}", board::app_start(l), board::loader_name(l)))
            .collect();
        format!(
            "the firmware starts at {start:#x}, where no supported bootloader puts it ({})",
            starts.join(", ")
        )
    })?;
    let mut image = Vec::new();
    for (i, Block { addr, data, .. }) in blocks.into_iter().enumerate() {
        let expected = start + image.len() as u32;
        ensure!(
            addr == expected,
            "the firmware is not one piece: block {i} is at {addr:#x}, expected {expected:#x}"
        );
        image.extend_from_slice(data);
    }
    ensure!(!image.is_empty(), "the UF2 file holds no firmware");
    let built = diagwire::find_image_ident(&image)
        .map(|ident| {
            let Some(board) = crate::protocol::zephyr_board(ident.board_name()) else {
                bail!(
                    "this firmware names a board Zephyr would not give: {}",
                    ident.board_name().escape_ascii()
                );
            };
            Ok(Release {
                version: ident.firmware_version,
                board,
            })
        })
        .transpose()?;
    Ok(Image {
        loader,
        build_id: diagwire::find_build_id(&image),
        built,
        bytes: image,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::protocol::tests::fixture;

    pub(crate) fn block(addr: u32, data: &[u8], family: u32) -> Vec<u8> {
        let mut b = vec![0u8; BLOCK];
        let words = [
            MAGIC_START0,
            MAGIC_START1,
            FLAG_FAMILY_ID,
            addr,
            data.len() as u32,
            0,
            1,
            family,
        ];
        for (i, w) in words.iter().enumerate() {
            b[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        b[32..32 + data.len()].copy_from_slice(data);
        b[508..].copy_from_slice(&MAGIC_END.to_le_bytes());
        b
    }

    const APP_START: u32 = 0x26000;

    #[test]
    fn consecutive_blocks_join_into_one_image() {
        let mut file = block(APP_START, &[1; 256], NRF52840_FAMILY);
        file.extend(block(APP_START + 256, &[2; 256], NRF52840_FAMILY));
        let image = image(&file).unwrap();
        assert_eq!(image.bytes.len(), 512);
        assert_eq!((image.bytes[0], image.bytes[511]), (1, 2));
    }

    #[test]
    fn the_start_address_names_the_bootloader() {
        let adafruit = image(&block(0x26000, &[1; 256], NRF52840_FAMILY)).unwrap();
        let nordic = image(&block(0x1000, &[1; 256], NRF52840_FAMILY)).unwrap();
        assert_eq!(adafruit.loader, Loader::Adafruit);
        assert_eq!(nordic.loader, Loader::Nordic);
    }

    #[test]
    fn a_gap_after_the_nordic_start_is_refused() {
        let mut file = block(0x1000, &[1; 256], NRF52840_FAMILY);
        file.extend(block(0x1200, &[2; 256], NRF52840_FAMILY));
        let err = image(&file).unwrap_err();
        assert!(err.to_string().contains("0x1100"), "{err}");
    }

    #[test]
    fn a_block_for_another_chip_is_refused() {
        let err = image(&block(APP_START, &[1; 256], 0x1c5f_21b0)).unwrap_err();
        assert!(err.to_string().contains("nRF52840"), "{err}");
    }

    #[test]
    fn an_image_starting_elsewhere_is_refused() {
        let err = image(&block(0x27000, &[1; 256], NRF52840_FAMILY)).unwrap_err();
        assert!(err.to_string().contains("0x27000"), "{err}");
    }

    #[test]
    fn a_gap_between_blocks_is_refused() {
        let mut file = block(APP_START, &[1; 256], NRF52840_FAMILY);
        file.extend(block(APP_START + 512, &[2; 256], NRF52840_FAMILY));
        let err = image(&file).unwrap_err();
        assert!(err.to_string().contains("0x26200"), "{err}");
    }

    #[test]
    fn a_file_that_is_not_uf2_is_refused() {
        assert!(image(&[0u8; 100]).is_err());
        assert!(image(&[0u8; BLOCK]).is_err());
        assert!(image(&[]).is_err());
    }

    #[test]
    fn a_block_claiming_more_than_it_can_hold_is_refused() {
        let mut file = block(APP_START, &[1; 256], NRF52840_FAMILY);
        file[16..20].copy_from_slice(&477u32.to_le_bytes());
        let err = image(&file).unwrap_err();
        assert!(err.to_string().contains("claims"), "{err}");
    }

    #[test]
    fn a_block_without_the_family_flag_is_refused() {
        let mut file = block(APP_START, &[1; 256], NRF52840_FAMILY);
        file[8..12].copy_from_slice(&0u32.to_le_bytes());
        let err = image(&file).unwrap_err();
        assert!(err.to_string().contains("nRF52840"), "{err}");
    }

    fn file_of(payload: &[u8]) -> Vec<u8> {
        payload
            .chunks(256)
            .enumerate()
            .flat_map(|(i, c)| block(APP_START + 256 * i as u32, c, NRF52840_FAMILY))
            .collect()
    }

    fn gnu_build_id_note(id: [u8; 20]) -> Vec<u8> {
        let mut note = [4u32, 20, 3].map(u32::to_le_bytes).concat();
        note.extend_from_slice(b"GNU\0");
        note.extend_from_slice(&id);
        note
    }

    #[test]
    fn an_image_carries_the_start_of_its_build_id() {
        let id: [u8; 20] = std::array::from_fn(|i| i as u8 + 1);
        let mut payload = vec![0xee; 300];
        payload.extend(gnu_build_id_note(id));
        payload.resize(1024, 0xee);
        let image = image(&file_of(&payload)).unwrap();
        assert_eq!(image.build_id, Some([1, 2, 3, 4, 5, 6, 7, 8]));
        assert_eq!(super::image(&file_of(&[0xee; 512])).unwrap().build_id, None);
    }

    pub(crate) fn identity_payload(version: [u8; 3], board: &[u8]) -> Vec<u8> {
        let mut record = fixture("frozen/image-ident.hex");
        record[9..12].copy_from_slice(&version);
        record[22] = board.len() as u8;
        record[23..55].fill(0);
        record[23..23 + board.len()].copy_from_slice(board);
        let mut payload = vec![0xee; 700];
        payload.extend(record);
        payload.resize(1024, 0xee);
        payload
    }

    #[test]
    fn an_image_states_its_release_in_its_identity_record_whatever_its_file_is_called() {
        let mut payload = vec![0xee; 700];
        payload.extend(fixture("frozen/image-ident.hex"));
        payload.resize(1024, 0xee);
        let image = image(&file_of(&payload)).unwrap();
        let holyiot = Release {
            version: [1, 2, 3],
            board: crate::protocol::HOLYIOT.clone(),
        };
        assert_eq!(image.release("zephyr.uf2"), Some(holyiot.clone()));
        assert_eq!(
            image.release("spare-dongle-0.12.0-promicro_nrf52840.uf2"),
            Some(holyiot)
        );
    }

    #[test]
    fn an_image_whose_record_names_a_board_zephyr_would_not_give_is_refused() {
        for name in [&b"Holyiot-USB"[..], b""] {
            let err = image(&file_of(&identity_payload([1, 2, 3], name))).unwrap_err();
            assert!(
                err.to_string()
                    .contains("names a board Zephyr would not give"),
                "{err}"
            );
        }
    }

    #[test]
    fn an_image_without_a_record_takes_its_release_from_a_release_file_name() {
        let image = image(&file_of(&[0xee; 512])).unwrap();
        assert_eq!(
            image.release("spare-dongle-0.12.0-holyiot_nrf52840_usb.uf2"),
            Some(Release {
                version: [0, 12, 0],
                board: crate::protocol::HOLYIOT.clone(),
            })
        );
        for name in [
            "zephyr.uf2",
            "spare-dongle-0.12-holyiot_nrf52840_usb.uf2",
            "spare-dongle-0.12.0-.uf2",
            "spare-dongle-0.12.0-Holyiot-USB.uf2",
            "spare-dongle-0.12.0-holyiot_nrf52840_usb.bin",
            "spare-dongle-0.x.0-holyiot_nrf52840_usb.uf2",
            "other-0.12.0-holyiot_nrf52840_usb.uf2",
        ] {
            assert_eq!(image.release(name), None, "{name}");
        }
    }

    #[test]
    fn a_file_without_data_is_refused() {
        let err = image(&block(APP_START, &[], NRF52840_FAMILY)).unwrap_err();
        assert!(err.to_string().contains("no firmware"), "{err}");
    }
}
