//! `ai::UnicodeString`, which the suites take for text: a pointer to Illustrator's string, which
//! its suite creates and destroys.

use illustrator_sdk as sdk;

use crate::suites::call;

pub struct UnicodeString {
    raw: sdk::ai_UnicodeString,
    suite: &'static sdk::AIUnicodeStringSuite,
}

impl UnicodeString {
    pub fn new(suite: &'static sdk::AIUnicodeStringSuite, text: &str) -> Self {
        let mut raw = sdk::ai_UnicodeString::default();
        call!(suite.Initialize(
            &mut raw,
            text.as_ptr().cast(),
            text.len() as sdk::ai_UnicodeString_offset_type,
            sdk::AICharacterEncoding_kAIUTF8CharacterEncoding,
        ));
        Self { raw, suite }
    }

    /// The string as the suites take it; it stays valid while `self` lives.
    pub fn raw(&self) -> &sdk::ai_UnicodeString {
        &self.raw
    }
}

impl Drop for UnicodeString {
    fn drop(&mut self) {
        let suite = self.suite;
        call!(suite.Destroy(&mut self.raw));
    }
}
