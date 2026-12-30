//! The Images page (make a picture, see what was made) and the Library page
//! (everything made, pasted or uploaded).

pub mod data;
mod make;
mod page;
pub mod rows;
mod thumbs;
mod video;
mod viewer;
mod wall;

pub use wall::menu_labels;

pub use page::{GalleryEvent, GalleryPage, Mode};
