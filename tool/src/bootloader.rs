use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};

use crate::format::hex;
use crate::protocol::{ZephyrBoard, zephyr_board};
use crate::uf2;

const PIN: &str = include_str!("../../tools/bootloader.sha256");
/// The bootloader's region, its config page included: what its own UF2 self-update copies.
const START: u32 = 0xf4000;
const END: u32 = 0xfe000;
/// The UF2 family the bootloader's own UF2 handler takes as an update of itself.
const UPDATE_FAMILY: u32 = 0xd663_823c;

/// A bootloader update ready to send: the bootloader's region of a pinned update file.
#[derive(Debug)]
pub struct Update {
    pub board: ZephyrBoard,
    pub tag: String,
    pub image: Vec<u8>,
}

struct Pinned {
    tag: String,
    board: ZephyrBoard,
    digest: String,
    file: String,
}

/// The update files the pin lists, `update-<board>_bootloader-<tag>_nosd.uf2`; the other files it
/// pins are not updates.
fn pinned(pin: &str) -> Result<Vec<Pinned>> {
    let mut lines = pin.lines();
    let tag = lines
        .next()
        .and_then(|l| l.strip_prefix("tag "))
        .context("the bootloader pin names no tag")?;
    let suffix = format!("_bootloader-{tag}_nosd.uf2");
    let mut out = Vec::new();
    for line in lines {
        let (digest, file) = line
            .split_once("  ")
            .with_context(|| format!("the bootloader pin holds a line it cannot read: {line}"))?;
        let Some(board) = file
            .strip_prefix("update-")
            .and_then(|rest| rest.strip_suffix(&suffix))
        else {
            continue;
        };
        out.push(Pinned {
            tag: tag.into(),
            board: zephyr_board(board.as_bytes())
                .with_context(|| format!("the bootloader pin names no board in {file}"))?,
            digest: digest.into(),
            file: file.into(),
        });
    }
    Ok(out)
}

pub fn update(file: &[u8]) -> Result<Update> {
    update_from(PIN, file)
}

fn update_from(pin: &str, file: &[u8]) -> Result<Update> {
    let mut all = pinned(pin)?;
    let digest = hex(&Sha256::digest(file));
    let Some(at) = all.iter().position(|p| p.digest == digest) else {
        let names: Vec<_> = all.into_iter().map(|p| p.file).collect();
        bail!(
            "it is none of the bootloader updates this tool installs: {}",
            names.join(", ")
        );
    };
    let mut image = vec![0xff; (END - START) as usize];
    let mut found = false;
    for (i, uf2::Block { addr, family, data }) in uf2::blocks(file)?.into_iter().enumerate() {
        ensure!(
            family == Some(UPDATE_FAMILY),
            "block {i} has UF2 family {}, not a bootloader update's",
            uf2::family_name(family)
        );
        if !(START..END).contains(&addr) {
            continue;
        }
        let at = (addr - START) as usize;
        image
            .get_mut(at..at + data.len())
            .context("a block runs past the bootloader's region")?
            .copy_from_slice(data);
        found = true;
    }
    ensure!(found, "it holds nothing in the bootloader's region");
    let p = all.swap_remove(at);
    Ok(Update {
        board: p.board,
        tag: p.tag,
        image,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{HOLYIOT, PRO_MICRO, SUPERMINI};
    use crate::uf2::tests::block;

    const FAMILY: u32 = UPDATE_FAMILY;
    const SUPERMINI_UPDATE: &str = "update-supermini_nrf52840_bootloader-0.11.0-spare.1_nosd.uf2";

    /// The blocks of a shipped update file: the MBR, the bootloader, its config page and UICR.
    fn update_file() -> Vec<u8> {
        let mut f = block(0x0, &[0xaa; 256], FAMILY);
        f.extend(block(0xf4000, &[1; 256], FAMILY));
        f.extend(block(0xfd800, &[2; 256], FAMILY));
        f.extend(block(0x1000_1000, &[3; 4], FAMILY));
        f
    }

    fn pin_for(file: &[u8], name: &str) -> String {
        let digest = hex(&Sha256::digest(file));
        format!("tag 0.11.0-spare.1\n{digest}  {name}\n")
    }

    #[test]
    fn the_real_pin_names_an_update_for_each_known_board() {
        let pinned = pinned(PIN).unwrap();
        assert_eq!(pinned.len(), 3);
        let known = [&PRO_MICRO, &SUPERMINI, &HOLYIOT];
        assert!(pinned.iter().all(|p| known.contains(&&p.board)));
    }

    #[test]
    fn a_pinned_file_gives_its_board_tag_and_bootloader_region() {
        let file = update_file();
        let u = update_from(&pin_for(&file, SUPERMINI_UPDATE), &file).unwrap();
        assert_eq!(u.board.as_str(), "supermini_nrf52840");
        assert_eq!(u.tag, "0.11.0-spare.1");
        assert_eq!(u.image.len(), 0xa000);
        assert_eq!(u.image[..256], [1; 256]);
        assert_eq!(u.image[256], 0xff);
        assert_eq!(u.image[0x9800..0x9900], [2; 256]);
        assert_eq!(u.image[0x9fff], 0xff);
    }

    #[test]
    fn a_file_not_pinned_is_refused_naming_the_pinned_ones() {
        let err = update_from(&pin_for(b"other", SUPERMINI_UPDATE), &update_file())
            .unwrap_err()
            .to_string();
        assert!(err.contains(SUPERMINI_UPDATE), "{err}");
    }

    #[test]
    fn a_pinned_file_of_firmware_blocks_is_refused() {
        let file = block(0xf4000, &[1; 256], crate::uf2::NRF52840_FAMILY);
        assert!(update_from(&pin_for(&file, SUPERMINI_UPDATE), &file).is_err());
    }

    #[test]
    fn a_pinned_file_with_nothing_in_the_bootloader_region_is_refused() {
        let file = block(0x26000, &[1; 256], FAMILY);
        assert!(update_from(&pin_for(&file, SUPERMINI_UPDATE), &file).is_err());
    }
}
