// `concat!` takes only literals.
macro_rules! tool_name {
    () => {
        "spare-dongle"
    };
}

pub const TOOL: &str = tool_name!();
pub const PRODUCT: &str = "SpareDongle";

/// Declares a fieldless enum with an `ALL` that cannot omit a variant.
#[macro_export]
macro_rules! with_all {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident { $($(#[$variant_meta:meta])* $variant:ident),+ $(,)? }
    ) => {
        $(#[$meta])*
        $vis enum $name {
            $($(#[$variant_meta])* $variant),+
        }

        impl $name {
            pub const ALL: [Self; [$(stringify!($variant)),+].len()] = [$(Self::$variant),+];
        }
    };
}

pub mod device;
pub mod protocol;
pub mod report;
pub mod words;
