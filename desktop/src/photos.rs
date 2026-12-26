use diagclient::protocol::{HOLYIOT, PRO_MICRO, SUPER52840, ZephyrBoard};

// The photos are to one scale.
const PHOTOS: [(&ZephyrBoard, &[u8]); 3] = [
    (&PRO_MICRO, include_bytes!("../data/pro-micro.png")),
    (&SUPER52840, include_bytes!("../data/super52840.png")),
    (&HOLYIOT, include_bytes!("../data/holyiot.png")),
];

/// A PNG file.
pub fn of(board: &ZephyrBoard) -> Option<&'static [u8]> {
    let (_, png) = PHOTOS.iter().find(|(of, _)| *of == board)?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use diagclient::protocol::zephyr_board;
    use spare_dongle_host::board::known;

    use super::*;

    #[test]
    fn every_known_board_has_a_photo_of_its_own() {
        let mut photos: Vec<&[u8]> = known().map(|board| of(board).unwrap()).collect();
        assert!(photos.iter().all(|photo| photo.starts_with(b"\x89PNG")));
        let all = photos.len();
        photos.sort_unstable();
        photos.dedup();
        assert_eq!(photos.len(), all);
        assert_eq!(of(&zephyr_board(b"nice_nano").unwrap()), None);
    }
}
