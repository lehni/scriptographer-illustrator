//! Scriptographer's panels: Illustrator panels whose views hold an `EguiView`, each shown and
//! hidden from an item in the Window menu.

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::NSView;

use illustrator_sdk as sdk;

use crate::{
    egui_view::{EguiView, Ui},
    suites::{OptionalSuite, Suites, call, check},
    unicode::UnicodeString,
};

pub struct Panel {
    panel: sdk::AIPanelRef,
    /// Held so the view lives as long as the panel.
    view: Retained<EguiView>,
}

/// Adds the Window menu's item for the panel, during startup, as Illustrator requires.
pub fn add_menu_item(
    plugin: sdk::SPPluginRef,
    suites: &Suites,
    title: &str,
) -> Result<sdk::AIMenuItemHandle, sdk::ASErr> {
    let menu = suites.menu;
    let text = UnicodeString::new(suites.unicode_string, title);
    let name =
        std::ffi::CString::new(format!("{title} Panel")).map_err(|_| sdk::kSPBadParameterError)?;
    let mut data = sdk::AIPlatformAddMenuItemDataUS {
        groupName: sdk::kOtherPalettesMenuGroup.as_ptr(),
        // The text stays alive until the item is added, and Illustrator copies it.
        itemText: sdk::ai_UnicodeString {
            fImpl: text.raw().fImpl,
        },
    };
    let mut item = std::ptr::null_mut();
    check(call!(menu.AddMenuItem(
        plugin,
        name.as_ptr(),
        &mut data,
        0,
        &mut item
    )))?;
    Ok(item)
}

impl Panel {
    /// Makes the panel `id` called `title`, which `ui` draws.
    pub fn create(
        plugin: sdk::SPPluginRef,
        suites: &Suites,
        id: &str,
        title: &str,
        ui: Ui,
    ) -> Result<Self, sdk::ASErr> {
        let panel_suite = suites.panel;
        let id = UnicodeString::new(suites.unicode_string, id);
        let title = UnicodeString::new(suites.unicode_string, title);
        let minimum = sdk::AISize {
            width: 200.0,
            height: 120.0,
        };
        let mut panel = std::ptr::null_mut();
        check(call!(panel_suite.Create(
            plugin,
            id.raw(),
            title.raw(),
            1,
            &minimum,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut panel,
        )))?;
        let preferred = sdk::AISize {
            width: 320.0,
            height: 400.0,
        };
        call!(panel_suite.SetPreferredSizes(panel, &preferred));

        let mut host = std::ptr::null_mut();
        check(call!(panel_suite.GetPlatformWindow(panel, &mut host)))?;
        let mtm = MainThreadMarker::new().ok_or(sdk::kSPUnimplementedError)?;
        // SAFETY: on macOS the panel's platform window is its NSView, which Illustrator keeps
        // while the panel exists.
        let host =
            unsafe { Retained::retain(host.cast::<NSView>()) }.ok_or(sdk::kSPUnimplementedError)?;
        let view = EguiView::new(mtm, host.bounds(), ui);
        host.addSubview(&view);
        call!(panel_suite.Show(panel, 1));
        Ok(Self { panel, view })
    }

    /// Draws the panel again, as what it shows changed outside its own events.
    pub fn repaint(&self) {
        self.view.request_repaint(0.0);
    }

    /// Illustrator's panel.
    pub fn raw(&self) -> sdk::AIPanelRef {
        self.panel
    }

    /// Whether this is Illustrator's panel `panel`.
    pub fn is(&self, panel: sdk::AIPanelRef) -> bool {
        self.panel == panel
    }

    /// Has Illustrator call `closed` when the user closes the panel.
    pub fn on_closed(&self, suites: &Suites, closed: extern "C" fn(sdk::AIPanelRef)) {
        let panel_suite = suites.panel;
        call!(panel_suite.SetClosedNotifyProc(self.panel, Some(closed)));
    }

    /// Gives the panel a menu of `items`, each an id, its text (none for a separator) and whether
    /// it's enabled, which calls `picked` with the id the user picked; no menu without items.
    pub fn set_menu(
        &self,
        suites: &Suites,
        items: &[(u32, Option<String>, bool)],
        picked: extern "C" fn(sdk::AIPanelRef, u32),
    ) {
        let Some(menus) = OptionalSuite::<sdk::AIPanelFlyoutMenuSuite>::acquire(
            suites.basic,
            sdk::kAIPanelFlyoutMenuSuite,
            sdk::kAIPanelFlyoutMenuSuiteVersion,
        ) else {
            return;
        };
        let (panel_suite, menu_suite) = (suites.panel, menus.suite);
        let mut old = std::ptr::null_mut();
        call!(panel_suite.GetFlyoutMenu(self.panel, &mut old));
        let mut menu = std::ptr::null_mut();
        if !items.is_empty() && call!(menu_suite.Create(&mut menu)) == 0 {
            for (id, text, enabled) in items {
                match text {
                    Some(text) => {
                        let text = UnicodeString::new(suites.unicode_string, text);
                        call!(menu_suite.AppendItem(menu, *id, text.raw()));
                        call!(menu_suite.SetItemEnabled(menu, *id, u8::from(*enabled)));
                    }
                    None => {
                        call!(menu_suite.AppendSeparator(menu, *id));
                    }
                }
            }
            call!(panel_suite.SetFlyoutMenuProc(self.panel, Some(picked)));
        }
        call!(panel_suite.SetFlyoutMenu(self.panel, menu));
        if !old.is_null() {
            call!(menu_suite.Destroy(old));
        }
    }

    pub fn hide(&self, suites: &Suites) {
        let panel_suite = suites.panel;
        call!(panel_suite.Show(self.panel, 0));
    }

    pub fn show(&self, suites: &Suites) {
        let panel_suite = suites.panel;
        call!(panel_suite.Show(self.panel, 1));
    }

    pub fn toggle(&self, suites: &Suites) {
        let panel_suite = suites.panel;
        let mut is_shown = 0;
        call!(panel_suite.IsShown(self.panel, &mut is_shown));
        call!(panel_suite.Show(self.panel, (is_shown == 0) as _));
    }

    /// Illustrator requires panels to be destroyed when it shuts down.
    pub fn destroy(self, suites: &Suites) {
        let panel_suite = suites.panel;
        self.view.removeFromSuperview();
        call!(panel_suite.Destroy(self.panel));
    }
}

/// Makes `panel` `size` points large, its least and preferred size too, as palettes are.
pub fn fit(suites: &Suites, panel: sdk::AIPanelRef, size: egui::Vec2) {
    let panel_suite = suites.panel;
    let size = sdk::AISize {
        width: size.x.ceil().into(),
        height: size.y.ceil().into(),
    };
    call!(panel_suite.SetMinimumSize(panel, &size));
    call!(panel_suite.SetPreferredSizes(panel, &size));
    call!(panel_suite.SetSize(panel, &size));
}
