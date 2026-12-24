//! Copies OneNote notebooks into a Split Brain domain, in two stages: `fetch`
//! writes converted pages to a folder, and `upload` creates the documents.

pub mod convert;
pub mod graph;
pub mod names;
pub mod stage;
pub mod upload;
