//! `ai::FilePath`, which the suites take for files: a pointer to Illustrator's path, which its
//! suite creates and destroys.

use illustrator_sdk as sdk;

use crate::suites::{MISSING, OptionalSuite, Suites, call, check};
use crate::unicode::UnicodeString;

pub struct FilePath {
    pub raw: sdk::ai_FilePath,
    pub suite: &'static sdk::AIFilePathSuite,
    unicode_string: &'static sdk::AIUnicodeStringSuite,
    _acquired: OptionalSuite<sdk::AIFilePathSuite>,
}

impl FilePath {
    /// An empty path, for a suite to fill in.
    pub fn empty(suites: &Suites) -> Result<Self, sdk::ASErr> {
        let acquired = OptionalSuite::<sdk::AIFilePathSuite>::acquire(
            suites.basic,
            sdk::kAIFilePathSuite,
            sdk::kAIFilePathSuiteVersion,
        )
        .ok_or(MISSING)?;
        let suite = acquired.suite;
        let mut raw = sdk::ai_FilePath::default();
        check(call!(suite.NewFilePath(&mut raw)))?;
        Ok(Self {
            raw,
            suite,
            unicode_string: suites.unicode_string,
            _acquired: acquired,
        })
    }

    /// The path of `text`, a file's path.
    pub fn from(suites: &Suites, text: &str) -> Result<Self, sdk::ASErr> {
        let mut path = Self::empty(suites)?;
        let suite = path.suite;
        let text = UnicodeString::new(suites.unicode_string, text);
        check(call!(suite.Set(text.raw(), 0, 0, &mut path.raw)))?;
        Ok(path)
    }

    /// The full path, if the file exists.
    pub fn existing(&self) -> Option<String> {
        let suite = self.suite;
        let mut path = UnicodeString::empty(self.unicode_string);
        let mut is_file = 0;
        let exists = suite.Exists.is_some_and(|exists| {
            // SAFETY: the suite's function, with the path and buffers it fills in.
            unsafe { exists(&self.raw, 0, path.raw_mut(), &mut is_file) != 0 }
        });
        exists.then(|| path.text())
    }
}

impl Drop for FilePath {
    fn drop(&mut self) {
        let suite = self.suite;
        call!(suite.DeleteFilePath(&mut self.raw));
    }
}
