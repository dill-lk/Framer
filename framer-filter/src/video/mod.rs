//! Video filters.

pub mod crop;
pub mod fade;
pub mod scale;

pub use crop::CropFilter;
pub use fade::FadeFilter;
pub use scale::ScaleFilter;
