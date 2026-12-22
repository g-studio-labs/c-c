//! What a composer needs, for comments and messages alike: the field keeps the
//! markdown and shows each mention or file as its name.
//!
//! Positions in a text are UTF-16 units, which is what Kotlin counts with.
//! Swift counts them as `String.utf16`.

use cac_core::{edit_pieces, EditPiece, MentionEdit};

use crate::CacCore;

/// A mention or an attachment inside the composer's markdown: shown as
/// `label`, deleted whole.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ComposerChip {
    pub start: u32,
    pub end: u32,
    pub label: String,
}

pub(crate) fn units_in(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

fn chips(text: &str, base_url: &str) -> Vec<ComposerChip> {
    let mut at = 0;
    edit_pieces(text, base_url)
        .into_iter()
        .filter_map(|piece| {
            let (written, label) = match piece {
                EditPiece::Text(text) => (text, None),
                EditPiece::Mention(token) | EditPiece::File(token) => (token.text, Some(token.label)),
            };
            let start = at;
            at += units_in(&written);
            label.map(|label| ComposerChip { start, end: at, label })
        })
        .collect()
}

/// Erasing part of a chip erases all of it: half a mention is a loose address
/// in the message. `cursor` is where it was left.
fn erase_whole(before: &str, after: String, cursor: u32, base_url: &str) -> MentionEdit {
    let was: Vec<u16> = before.encode_utf16().collect();
    let now: Vec<u16> = after.encode_utf16().collect();
    let at = cursor as usize;
    let gone = was.len().saturating_sub(now.len());
    let plain_erase = gone > 0 && at <= now.len() && was[..at] == now[..at] && was[at + gone..] == now[at..];
    if !plain_erase {
        return MentionEdit { text: after, cursor };
    }
    let (mut from, mut to) = (at, at + gone);
    for chip in chips(before, base_url) {
        let (start, end) = (chip.start as usize, chip.end as usize);
        if start < to && end > from {
            from = from.min(start);
            to = to.max(end);
        }
    }
    let text = String::from_utf16_lossy(&[&was[..from], &was[to..]].concat());
    MentionEdit { text, cursor: from as u32 }
}

#[uniffi::export]
impl CacCore {
    pub fn composer_chips(&self, text: String) -> Vec<ComposerChip> {
        self.within(|core| chips(&text, core.base_url()))
    }

    /// What the composer keeps after the keyboard turned `before` into
    /// `after`, leaving the cursor there.
    pub fn composer_change(&self, before: String, after: String, cursor: u32) -> MentionEdit {
        self.within(|core| erase_whole(&before, after, cursor, core.base_url()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Breakages it catches: a chip that starts or ends off by what precedes
    /// it, and an outside link turned into one.
    #[test]
    fn a_mention_and_a_file_are_chips_and_the_rest_is_text() {
        let mention = "[@ana](cac:user/0b9c1f5e-1111-4222-8333-444455556666)";
        let file = "![a.png](/api/v1/task-spaces/s1/chat/attachments/a1/raw)";
        let text = format!("ñ🎉 {mention} y [web](https://x.example) {file}");
        let found = chips(&text, "https://cac.example");
        let units: Vec<u16> = text.encode_utf16().collect();
        let written: Vec<String> = found.iter().map(|chip| String::from_utf16(&units[chip.start as usize..chip.end as usize]).unwrap()).collect();
        assert_eq!(written, [mention, file]);
        assert_eq!(found.iter().map(|chip| chip.label.as_str()).collect::<Vec<_>>(), ["@ana", "a.png"]);
    }

    /// Breakages it catches: a backspace that leaves half a mention, one that
    /// takes a mention it did not touch, and typing taken for erasing.
    #[test]
    fn erasing_part_of_a_mention_erases_all_of_it() {
        let mention = "[@ana](cac:user/0b9c1f5e-1111-4222-8333-444455556666)";
        let before = format!("🎉 {mention} ok");
        let end = units_in(&format!("🎉 {mention}"));
        let change = |after: String, cursor: u32| erase_whole(&before, after, cursor, "https://cac.example");

        let mut broken = before.clone();
        broken.remove("🎉 ".len() + mention.len() - 1);
        assert_eq!(change(broken, end - 1), MentionEdit { text: "🎉  ok".into(), cursor: 3 });

        // The space after it, and a letter typed, are just that.
        let spaceless = format!("🎉 {mention}ok");
        assert_eq!(change(spaceless.clone(), end), MentionEdit { text: spaceless, cursor: end });
        let typed = format!("{before}!");
        assert_eq!(change(typed.clone(), units_in(&typed)), MentionEdit { text: typed.clone(), cursor: units_in(&typed) });
    }
}
