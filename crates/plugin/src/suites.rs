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

#[derive(Clone, Copy)]
pub struct Suites {
    pub basic: &'static sdk::SPBasicSuite,
    pub access: &'static sdk::SPAccessSuite,
    pub notifier: &'static sdk::AINotifierSuite,
    pub unicode_string: &'static sdk::AIUnicodeStringSuite,
    pub menu: &'static sdk::AIMenuSuite,
    pub panel: &'static sdk::AIPanelSuite,
    pub art: &'static sdk::AIArtSuite,
    pub path: &'static sdk::AIPathSuite,
    pub path_style: &'static sdk::AIPathStyleSuite,
    pub document: &'static sdk::AIDocumentSuite,
    pub app_context: &'static sdk::AIAppContextSuite,
    pub uid_utils: &'static sdk::AIUIDUtilsSuite,
    pub counted: &'static sdk::AICountedObjectSuite,
    pub layer: &'static sdk::AILayerSuite,
    pub undo: &'static sdk::AIUndoSuite,
    pub tool: &'static sdk::AIToolSuite,
    pub live_effect: &'static sdk::AILiveEffectSuite,
    pub dictionary: &'static sdk::AIDictionarySuite,
    pub preference: &'static sdk::AIPreferenceSuite,
    pub ui_theme: &'static sdk::AIUIThemeSuite,
    pub document_list: &'static sdk::AIDocumentListSuite,
    pub art_style: &'static sdk::AIArtStyleSuite,
    pub art_style_parser: &'static sdk::AIArtStyleParserSuite,
    pub gradient: &'static sdk::AIGradientSuite,
    pub symbol: &'static sdk::AISymbolSuite,
    pub pattern: &'static sdk::AIPatternSuite,
    pub hard_soft: &'static sdk::AIHardSoftSuite,
    pub group: &'static sdk::AIGroupSuite,
}

/// The name and version of each suite, as `Suites` holds them, to acquire and release them.
const SUITES: [(&CStr, u32); 27] = [
    (sdk::kSPAccessSuite, sdk::kSPAccessSuiteVersion),
    (sdk::kAINotifierSuite, sdk::kAINotifierSuiteVersion),
    (
        sdk::kAIUnicodeStringSuite,
        sdk::kAIUnicodeStringSuiteVersion,
    ),
    (sdk::kAIMenuSuite, sdk::kAIMenuSuiteVersion),
    (sdk::kAIPanelSuite, sdk::kAIPanelSuiteVersion),
    (sdk::kAIArtSuite, sdk::kAIArtSuiteVersion),
    (sdk::kAIPathSuite, sdk::kAIPathSuiteVersion),
    (sdk::kAIPathStyleSuite, sdk::kAIPathStyleSuiteVersion),
    (sdk::kAIDocumentSuite, sdk::kAIDocumentSuiteVersion),
    (sdk::kAIAppContextSuite, sdk::kAIAppContextSuiteVersion),
    (sdk::kAIUIDUtilsSuite, sdk::kAIUIDUtilsSuiteVersion),
    (
        sdk::kAICountedObjectSuite,
        sdk::kAICountedObjectSuiteVersion,
    ),
    (sdk::kAILayerSuite, sdk::kAILayerSuiteVersion),
    (sdk::kAIUndoSuite, sdk::kAIUndoSuiteVersion),
    (sdk::kAIToolSuite, sdk::kAIToolSuiteVersion),
    (sdk::kAILiveEffectSuite, sdk::kAILiveEffectSuiteVersion),
    (sdk::kAIDictionarySuite, sdk::kAIDictionarySuiteVersion),
    (sdk::kAIPreferenceSuite, sdk::kAIPreferenceSuiteVersion),
    (sdk::kAIUIThemeSuite, sdk::kAIUIThemeSuiteVersion),
    (sdk::kAIDocumentListSuite, sdk::kAIDocumentListSuiteVersion),
    (sdk::kAIArtStyleSuite, sdk::kAIArtStyleSuiteVersion),
    (
        sdk::kAIArtStyleParserSuite,
        sdk::kAIArtStyleParserSuiteVersion,
    ),
    (sdk::kAIGradientSuite, sdk::kAIGradientSuiteVersion),
    (sdk::kAISymbolSuite, sdk::kAISymbolSuiteVersion),
    (sdk::kAIPatternSuite, sdk::kAIPatternSuiteVersion),
    (sdk::kAIHardSoftSuite, sdk::kAIHardSoftSuiteVersion),
    (sdk::kAIGroupSuite, sdk::kAIGroupSuiteVersion),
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
                art: &*pointers[5].cast(),
                path: &*pointers[6].cast(),
                path_style: &*pointers[7].cast(),
                document: &*pointers[8].cast(),
                app_context: &*pointers[9].cast(),
                uid_utils: &*pointers[10].cast(),
                counted: &*pointers[11].cast(),
                layer: &*pointers[12].cast(),
                undo: &*pointers[13].cast(),
                tool: &*pointers[14].cast(),
                live_effect: &*pointers[15].cast(),
                dictionary: &*pointers[16].cast(),
                preference: &*pointers[17].cast(),
                ui_theme: &*pointers[18].cast(),
                document_list: &*pointers[19].cast(),
                art_style: &*pointers[20].cast(),
                art_style_parser: &*pointers[21].cast(),
                gradient: &*pointers[22].cast(),
                symbol: &*pointers[23].cast(),
                pattern: &*pointers[24].cast(),
                hard_soft: &*pointers[25].cast(),
                group: &*pointers[26].cast(),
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

/// A suite the plug-in can do without, which Illustrator may have in the SDK's version or the one
/// before: released when dropped.
pub struct OptionalSuite<T: 'static> {
    basic: &'static sdk::SPBasicSuite,
    name: &'static CStr,
    version: u32,
    pub suite: &'static T,
}

impl<T> OptionalSuite<T> {
    /// The version Illustrator had.
    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn acquire(
        basic: &'static sdk::SPBasicSuite,
        name: &'static CStr,
        version: u32,
    ) -> Option<Self> {
        [version, version - 1].into_iter().find_map(|version| {
            let mut pointer = std::ptr::null();
            let error = call!(basic.AcquireSuite(name.as_ptr(), version as i32, &mut pointer));
            // SAFETY: Illustrator's suite of this name and version, which it keeps until released.
            (error == 0 && !pointer.is_null()).then(|| Self {
                basic,
                name,
                version,
                suite: unsafe { &*pointer.cast::<T>() },
            })
        })
    }
}

impl<T> Drop for OptionalSuite<T> {
    fn drop(&mut self) {
        let basic = self.basic;
        call!(basic.ReleaseSuite(self.name.as_ptr(), self.version as i32));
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

/// Illustrator's application context, which calls into the SDK from outside its messages (from
/// a panel's events) need while they run: pushed when made, popped when dropped.
pub struct AppContext {
    suite: &'static sdk::AIAppContextSuite,
    context: sdk::AIAppContextHandle,
}

impl AppContext {
    pub fn push(suites: &Suites, plugin: sdk::SPPluginRef) -> Self {
        let suite = suites.app_context;
        let mut context = std::ptr::null_mut();
        call!(suite.PushAppContext(plugin, &mut context));
        Self { suite, context }
    }
}

impl Drop for AppContext {
    fn drop(&mut self) {
        let suite = self.suite;
        call!(suite.PopAppContext(self.context));
    }
}
