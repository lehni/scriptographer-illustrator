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

    /// A string for a suite to fill in.
    pub fn empty(suite: &'static sdk::AIUnicodeStringSuite) -> Self {
        Self::new(suite, "")
    }

    /// The string as text.
    pub fn text(&self) -> String {
        text(self.suite, &self.raw)
    }

    /// The string for a suite to fill in.
    pub fn raw_mut(&mut self) -> &mut sdk::ai_UnicodeString {
        &mut self.raw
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

/// The text of `raw`, a string Illustrator made.
pub fn text(suite: &sdk::AIUnicodeStringSuite, raw: &sdk::ai_UnicodeString) -> String {
    let Some(utf16) = suite.UTF_16 else {
        return String::new();
    };
    let mut buffer = std::ptr::null();
    // SAFETY: the suite's function, which points `buffer` at the string's own UTF-16, valid while
    // it lives and isn't changed.
    let length = unsafe { utf16(raw, &mut buffer) };
    if buffer.is_null() {
        return String::new();
    }
    // SAFETY: as above, `length` units long.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(buffer, length) })
}

/// Sets `raw`, a string Illustrator made, to `text`.
pub fn assign(
    suite: &'static sdk::AIUnicodeStringSuite,
    raw: &mut sdk::ai_UnicodeString,
    text: &str,
) {
    let value = UnicodeString::new(suite, text);
    call!(suite.Assign(raw, value.raw()));
}
