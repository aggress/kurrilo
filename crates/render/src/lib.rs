//! kurrilo's drawing: the Direct3D renderer (Windows only), the layouts of the titlebar, tabs, splits, search
//! bar and command palette, which the window also hit-tests, and the box and block characters' shapes.

#![cfg_attr(not(windows), forbid(unsafe_code))]

pub mod activity;
pub mod bg_image;
pub mod chrome;
pub mod confirm;
pub mod copy;
#[cfg(windows)]
mod d3d;
pub mod drag;
pub mod field;
pub mod find;
pub mod held;
pub mod herdr;
pub mod keys;
pub mod marks;
pub mod menu;
pub mod palette;
pub mod paste;
pub mod settings;
#[cfg(windows)]
mod shape;
pub mod split;
pub mod sprite;
pub mod tabs;
pub mod tmux;
#[cfg(windows)]
pub use d3d::{PaneView, Renderer, Scene};
