// `concat!` takes only literals.
macro_rules! tool_name {
    () => {
        "spare-dongle"
    };
}

pub const TOOL: &str = tool_name!();
pub const PRODUCT: &str = "SpareDongle";

pub mod device;
pub mod protocol;
pub mod report;
pub mod words;
