//! A small application that hosts the admin and the content package: users, a session guard,
//! and pages of its own that show what is published.

mod app;
mod console;
pub mod docs;
pub mod models;
pub mod pages;
mod pictures;
pub mod seo;

pub use app::configure;
