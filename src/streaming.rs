//! Append-only text stabilisation for pseudo-streaming dictation.
//!
//! Whisper-style models re-decode an audio window and can revise their trailing words as more
//! speech arrives. We never retract characters already typed into another app, so this module
//! only exposes a prefix that two consecutive partial hypotheses agree on (LocalAgreement-2).
//! The remaining tail is inserted once when the final take is decoded.

use std::collections::VecDeque;

use unicode_segmentation::UnicodeSegmentation;

const AGREEMENT_WINDOW: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinalizeOutcome {
    /// The final text extends what was already typed. `tail` (possibly empty) is still missing.
    Append { tail: String },
    /// The final text disagrees with text that was already typed; nothing is appended.
    Diverged,
}

/// Tracks the stable prefix of a stream of partial hypotheses.
#[derive(Debug, Default)]
pub struct LocalAgreement {
    committed: String,
    recent: VecDeque<String>,
}

impl LocalAgreement {
    pub fn new() -> Self {
        Self::default()
    }

    /// Text that has been committed for insertion so far.
    pub fn committed(&self) -> &str {
        &self.committed
    }

    /// Feeds one partial hypothesis (normalised for whitespace here) and returns newly
    /// committed text that should be typed now. The result is empty until two hypotheses agree.
    pub fn observe(&mut self, hypothesis: &str) -> String {
        let hypothesis = normalise(hypothesis);
        if hypothesis.is_empty() {
            return String::new();
        }
        self.recent.push_back(hypothesis);
        while self.recent.len() > AGREEMENT_WINDOW {
            self.recent.pop_front();
        }
        if self.recent.len() < AGREEMENT_WINDOW {
            return String::new();
        }
        let first = &self.recent[0];
        let second = &self.recent[1];
        let common = common_grapheme_prefix(first, second);
        if !common.starts_with(&self.committed) {
            // The model revised even an already-typed prefix. We cannot retract it, so wait
            // for future hypotheses to extend beyond what was committed.
            return String::new();
        }
        let newly_committed = common[self.committed.len()..].to_owned();
        self.committed = common;
        newly_committed
    }

    /// Finishes the take. Only a tail that extends the typed prefix is ever appended; if the
    /// final hypothesis contradicts already typed text, the outcome is `Diverged`.
    pub fn finalize(&mut self, final_text: &str) -> FinalizeOutcome {
        let final_text = normalise(final_text);
        if !final_text.starts_with(&self.committed) {
            return FinalizeOutcome::Diverged;
        }
        let tail = final_text[self.committed.len()..].to_owned();
        self.committed = final_text;
        FinalizeOutcome::Append { tail }
    }
}

fn normalise(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Longest common prefix measured in extended grapheme clusters, so Thai vowels/tone marks
/// attached to the same base character are never split or typed prematurely.
fn common_grapheme_prefix(a: &str, b: &str) -> String {
    let mut end = 0;
    for (left, right) in a.graphemes(true).zip(b.graphemes(true)) {
        if left != right {
            break;
        }
        end += left.len();
    }
    a[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_hypothesis_is_withheld_until_the_next_one_agrees() {
        let mut agreement = LocalAgreement::new();
        assert_eq!(agreement.observe("สวัสดี"), "");
        assert_eq!(agreement.committed(), "");
        assert_eq!(agreement.observe("สวัสดีค่ะ"), "สวัสดี");
        assert_eq!(agreement.committed(), "สวัสดี");
    }

    #[test]
    fn growing_hypotheses_are_committed_one_decode_behind() {
        let mut agreement = LocalAgreement::new();
        let mut typed = String::new();
        let sequence = [
            "สวัสดี",
            "สวัสดีค่ะ",
            "สวัสดีค่ะ วันนี้",
            "สวัสดีค่ะ วันนี้เราจะ",
            "สวัสดีค่ะ วันนี้เราจะทดลอง",
        ];
        for hypothesis in sequence {
            let new_text = agreement.observe(hypothesis);
            if hypothesis == "สวัสดี" {
                assert_eq!(new_text, "");
            }
            typed.push_str(&new_text);
        }
        // The last hypothesis has not yet been confirmed by a following one.
        assert_eq!(typed, "สวัสดีค่ะ วันนี้เราจะ");
        assert_eq!(
            agreement.finalize("สวัสดีค่ะ วันนี้เราจะทดลองพิมพ์"),
            FinalizeOutcome::Append {
                tail: "ทดลองพิมพ์".to_owned()
            }
        );
        typed.push_str("ทดลองพิมพ์");
        assert_eq!(typed, "สวัสดีค่ะ วันนี้เราจะทดลองพิมพ์");
    }

    #[test]
    fn a_revision_stops_commitment_until_both_hypotheses_agree_again() {
        let mut agreement = LocalAgreement::new();
        assert_eq!(agreement.observe("สวัสดีค่ะ วันนี้"), "");
        assert_eq!(agreement.observe("สวัสดีค่ะ วันนี้เรา"), "สวัสดีค่ะ วันนี้");
        // A very different second hypothesis only shares the already committed prefix.
        assert_eq!(agreement.observe("สวัสดีค่ะ วันนี้จะ"), "");
        assert_eq!(agreement.committed(), "สวัสดีค่ะ วันนี้");
        assert_eq!(agreement.observe("สวัสดีค่ะ วันนี้จะสอบ"), "จะ");
        assert_eq!(agreement.committed(), "สวัสดีค่ะ วันนี้จะ");
    }

    #[test]
    fn final_text_may_replace_uncommitted_uncertain_words() {
        let mut agreement = LocalAgreement::new();
        assert_eq!(
            agreement.observe("สวัสดีค่ะ วันนี้เราจะทดลองพิมพ์ด้วยเสียงภาษาไทยนะคะ"),
            ""
        );
        assert_eq!(
            agreement.observe("สวัสดีค่ะ วันนี้เราจะทดลองพิมพ์ด้วยเสียงภาษาไทยในเครื่องมือ"),
            "สวัสดีค่ะ วันนี้เราจะทดลองพิมพ์ด้วยเสียงภาษาไทย"
        );
        // "นะคะ" and "ในเครื่องมือ" were never committed; the final take corrects both.
        assert_eq!(
            agreement.finalize("สวัสดีค่ะ วันนี้เราจะทดลองพิมพ์ด้วยเสียงภาษาไทยในเครื่องนี้"),
            FinalizeOutcome::Append {
                tail: "ในเครื่องนี้".to_owned()
            }
        );
    }

    #[test]
    fn contradicting_final_text_never_deletes_or_garbles_typed_text() {
        let mut agreement = LocalAgreement::new();
        assert_eq!(agreement.observe("สวัสดีครับ"), "");
        assert_eq!(agreement.observe("สวัสดีครับ"), "สวัสดีครับ");
        assert_eq!(agreement.finalize("สวัสดีค่ะ"), FinalizeOutcome::Diverged);
        assert_eq!(agreement.committed(), "สวัสดีครับ");
    }

    #[test]
    fn empty_final_only_succeeds_when_nothing_was_typed() {
        let mut empty = LocalAgreement::new();
        assert_eq!(
            empty.finalize(""),
            FinalizeOutcome::Append {
                tail: String::new()
            }
        );

        let mut typed = LocalAgreement::new();
        typed.observe("ครับ");
        typed.observe("ครับ");
        assert_eq!(typed.finalize(""), FinalizeOutcome::Diverged);
        assert_eq!(typed.committed(), "ครับ");
    }

    #[test]
    fn whitespace_is_normalised_and_leading_spaces_are_not_typed() {
        let mut agreement = LocalAgreement::new();
        assert_eq!(agreement.observe("  สวัสดี   ครับ\n"), "");
        assert_eq!(agreement.observe("สวัสดี ครับ"), "สวัสดี ครับ");
        assert_eq!(
            agreement.finalize("  สวัสดี ครับ  "),
            FinalizeOutcome::Append {
                tail: String::new()
            }
        );
    }

    #[test]
    fn common_prefix_never_splits_a_thai_grapheme_cluster() {
        // "ก้" and "กั" share the code point ก but differ in the combining mark that belongs
        // to the same grapheme cluster, so nothing may be committed yet.
        let mut agreement = LocalAgreement::new();
        assert_eq!(agreement.observe("ก้"), "");
        assert_eq!(agreement.observe("กั"), "");
        assert_eq!(agreement.committed(), "");

        // A complete cluster repeated in both hypotheses is safe to type.
        let mut agreement = LocalAgreement::new();
        assert_eq!(agreement.observe("น้ำ"), "");
        assert_eq!(agreement.observe("น้ำใจ"), "น้ำ");
    }
}
