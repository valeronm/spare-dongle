use crate::{Reader, Short};

pub const COMMIT_LEN: usize = 8;
pub const BUILD_ID_LEN: usize = 8;
pub const BUILD_ID_NOTE_HEADER_LEN: usize = 16;
const BUILD_ID_NOTE_HEADER: [u8; BUILD_ID_NOTE_HEADER_LEN] =
    *b"\x04\0\0\0\x14\0\0\0\x03\0\0\0GNU\0";

/// The first bytes of the build ID in `image`, or `None` in an image linked without one.
pub fn find_build_id(image: &[u8]) -> Option<[u8; BUILD_ID_LEN]> {
    let at = image
        .windows(BUILD_ID_NOTE_HEADER_LEN)
        .position(|w| w == BUILD_ID_NOTE_HEADER)?;
    image
        .get(at.checked_add(BUILD_ID_NOTE_HEADER_LEN)?..)?
        .first_chunk()
        .copied()
}

/// The bytes `IMGIDENT`, which start an `ImageIdent` wherever it lies in an image.
pub const IMAGE_IDENT_MAGIC: u64 = 0x544E_4544_4947_4D49;
pub const IMAGE_IDENT_FORMAT: u8 = 1;
pub const IMAGE_BOARD_MAX: usize = 32;

/// Placed in a firmware image at build time.
/// It only grows at its end, and `format` counts the layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct ImageIdent {
    pub magic: u64,
    pub format: u8,
    pub firmware_version: [u8; 3],
    pub commit_known: bool,
    pub dirty: bool,
    pub commit: [u8; COMMIT_LEN],
    pub board_len: u8,
    pub board: [u8; IMAGE_BOARD_MAX],
}

impl ImageIdent {
    pub fn board_name(&self) -> &[u8] {
        self.board
            .get(..usize::from(self.board_len).min(IMAGE_BOARD_MAX))
            .unwrap_or(&self.board)
    }
}

/// The first `ImageIdent` in `image`, or `None` in an image built before it existed.
pub fn find_image_ident(image: &[u8]) -> Option<ImageIdent> {
    let magic = IMAGE_IDENT_MAGIC.to_le_bytes();
    image
        .windows(magic.len())
        .enumerate()
        .filter(|(_, w)| *w == magic)
        .find_map(|(at, _)| {
            decode_image_ident(image.get(at.checked_add(magic.len())?..)?)
                .ok()
                .flatten()
        })
}

fn decode_image_ident(after_magic: &[u8]) -> Result<Option<ImageIdent>, Short> {
    let mut r = Reader::new(after_magic);
    let format = r.u8()?;
    let firmware_version = r.bytes()?;
    let (commit_known, dirty) = (r.u8()?, r.u8()?);
    let commit = r.bytes()?;
    let board_len = r.u8()?;
    let board = r.bytes()?;
    let flag = |b: u8| (b <= 1).then_some(b == 1);
    let (Some(commit_known), Some(dirty)) = (flag(commit_known), flag(dirty)) else {
        return Ok(None);
    };
    if format < IMAGE_IDENT_FORMAT || usize::from(board_len) > IMAGE_BOARD_MAX {
        return Ok(None);
    }
    Ok(Some(ImageIdent {
        magic: IMAGE_IDENT_MAGIC,
        format,
        firmware_version,
        commit_known,
        dirty,
        commit,
        board_len,
        board,
    }))
}
