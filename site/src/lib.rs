//! A small application that hosts the admin and the content package: users, a session guard,
//! and pages of its own that show what is published. [`themed`] is the same host with a theme in front.

mod app;
mod console;
pub mod docs;
pub mod models;
pub mod pages;
mod pictures;
mod reader;
pub mod seo;
pub mod themed;
mod written;

pub use app::configure;
