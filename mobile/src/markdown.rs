//! Markdown already split into blocks (`cac_core::markdown`), for a screen that
//! draws it with its own components.

use cac_core::markdown::{markdown_blocks, MarkdownBlock};

#[uniffi::export]
pub fn markdown(text: String) -> Vec<MarkdownBlock> {
    markdown_blocks(&text)
}
