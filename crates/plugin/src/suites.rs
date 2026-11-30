//! The SDK's suites the plug-in uses, acquired from Illustrator at startup.

use std::ffi::{CStr, c_void};

use illustrator_sdk as sdk;

/// A suite's function, which Illustrator always fills in: `call!(suite.Function(args))`.
macro_rules! call {
    ($suite:ident . $function:ident ($($arg:expr),* $(,)?)) => {
        match $suite.$function {
            // SAFETY: the suites come from Illustrator, and the callers pass what the SDK asks.
            Some(function) => unsafe { function($($arg),*) },
            None => $crate::suites::MISSING,
        }
    };
}
pub(crate) use call;

/// What a missing function in a suite returns: an SDK error (`'!FNC'`) of our own.
pub const MISSING: sdk::ASErr = i32::from_be_bytes(*b"!FNC");

/// What the plug-in returns when it panicked: an SDK error (`'!PNC'`) of our own.
pub const PANICKED: sdk::ASErr = i32::from_be_bytes(*b"!PNC");

/// Turns an SDK error code into a `Result`.
pub fn check(error: sdk::ASErr) -> Result<(), sdk::ASErr> {
    if error == 0 { Ok(()) } else { Err(error) }
}

pub struct Suites {
    pub basic: &'static sdk::SPBasicSuite,
    pub access: &'static sdk::SPAccessSuite,
    pub notifier: &'static sdk::AINotifierSuite,
    pub unicode_string: &'static sdk::AIUnicodeStringSuite,
    pub menu: &'static sdk::AIMenuSuite,
    pub panel: &'static sdk::AIPanelSuite,
}

/// The name and version of each suite, as `Suites` holds them, to acquire and release them.
const SUITES: [(&CStr, u32); 5] = [
    (sdk::kSPAccessSuite, sdk::kSPAccessSuiteVersion),
    (sdk::kAINotifierSuite, sdk::kAINotifierSuiteVersion),
    (
        sdk::kAIUnicodeStringSuite,
        sdk::kAIUnicodeStringSuiteVersion,
    ),
    (sdk::kAIMenuSuite, sdk::kAIMenuSuiteVersion),
    (sdk::kAIPanelSuite, sdk::kAIPanelSuiteVersion),
];

impl Suites {
    /// Acquires every suite, or names the first one Illustrator doesn't have.
    pub fn acquire(basic: &'static sdk::SPBasicSuite) -> Result<Self, String> {
        let mut pointers = [std::ptr::null::<c_void>(); SUITES.len()];
        for (index, (name, version)) in SUITES.into_iter().enumerate() {
            let pointer = &mut pointers[index];
            let error = call!(basic.AcquireSuite(name.as_ptr(), version as i32, pointer));
            if error != 0 || pointer.is_null() {
                release(basic, &SUITES[..index]);
                return Err(format!(
                    "{name:?} version {version}: error {}",
                    error_name(error)
                ));
            }
        }
        // SAFETY: Illustrator returned each suite for its name and version, which are in the
        // order of the fields, and keeps them until they are released.
        unsafe {
            Ok(Self {
                basic,
                access: &*pointers[0].cast(),
                notifier: &*pointers[1].cast(),
                unicode_string: &*pointers[2].cast(),
                menu: &*pointers[3].cast(),
                panel: &*pointers[4].cast(),
            })
        }
    }

    pub fn release(self) {
        release(self.basic, &SUITES);
    }
}

fn release(basic: &sdk::SPBasicSuite, suites: &[(&CStr, u32)]) {
    for (name, version) in suites {
        call!(basic.ReleaseSuite(name.as_ptr(), *version as i32));
    }
}

/// An SDK error, which is usually four characters (`'!SEL'`), else a number.
pub fn error_name(error: sdk::ASErr) -> String {
    let bytes = error.to_be_bytes();
    if bytes.iter().all(|byte| byte.is_ascii_graphic()) {
        format!("'{}'", String::from_utf8_lossy(&bytes))
    } else {
        error.to_string()
    }
}
