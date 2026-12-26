pub mod model;
pub mod page;
pub mod session;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod text;
pub mod worker;

pub mod photos {
    // The photos are to one scale.
    pub const PRO_MICRO: &[u8] = include_bytes!("../data/pro-micro.png");
    pub const SUPER52840: &[u8] = include_bytes!("../data/super52840.png");
    pub const HOLYIOT: &[u8] = include_bytes!("../data/holyiot.png");
}
