//! Modular Editor UI Panels (split from main.rs for fast incremental builds & maintainability).

mod assets_ui;
mod hierarchy_inspector;
mod toolbar;
mod viewport;
mod visual_tools;
mod soundtrack;
mod video;
mod cinema;
pub(crate) use video::VideoSettings;
