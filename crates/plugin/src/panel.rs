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
    /// Its flyout menu, if it has one, which goes with it.
    menu: Option<sdk::AIPanelFlyoutMenuRef>,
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
        Ok(Self {
            panel,
            menu: None,
            view,
        })
    }

    /// Gives the panel a flyout menu of `items`, each an ID and its text, with a separator before
    /// the ones whose text is empty; `chosen` is told the ID of the item the user picks.
    pub fn set_menu(
        &mut self,
        suites: &Suites,
        items: &[(u32, &str)],
        chosen: sdk::AIPanelFlyoutMenuProc,
    ) -> Result<(), sdk::ASErr> {
        let flyout = OptionalSuite::<sdk::AIPanelFlyoutMenuSuite>::acquire(
            suites.basic,
            sdk::kAIPanelFlyoutMenuSuite,
            sdk::kAIPanelFlyoutMenuSuiteVersion,
        )
        .ok_or(crate::suites::MISSING)?;
        let flyout_suite = flyout.suite;
        let mut menu = std::ptr::null_mut();
        check(call!(flyout_suite.Create(&mut menu)))?;
        for &(id, text) in items {
            if text.is_empty() {
                check(call!(flyout_suite.AppendSeparator(menu, id)))?;
            } else {
                let text = UnicodeString::new(suites.unicode_string, text);
                check(call!(flyout_suite.AppendItem(menu, id, text.raw())))?;
            }
        }
        self.menu = Some(menu);
        let panel_suite = suites.panel;
        check(call!(panel_suite.SetFlyoutMenu(self.panel, menu)))?;
        check(call!(panel_suite.SetFlyoutMenuProc(self.panel, chosen)))
    }

    /// Draws the panel again, as what it shows changed outside its own events.
    pub fn repaint(&self) {
        self.view.request_repaint(0.0);
    }

    pub fn show(&self, suites: &Suites) {
        let panel_suite = suites.panel;
        call!(panel_suite.Show(self.panel, 1));
        self.repaint();
    }

    pub fn toggle(&self, suites: &Suites) {
        let panel_suite = suites.panel;
        let mut is_shown = 0;
        call!(panel_suite.IsShown(self.panel, &mut is_shown));
        call!(panel_suite.Show(self.panel, (is_shown == 0) as _));
        self.repaint();
    }

    /// Illustrator requires panels to be destroyed when it shuts down.
    pub fn destroy(self, suites: &Suites) {
        let panel_suite = suites.panel;
        self.view.removeFromSuperview();
        call!(panel_suite.Destroy(self.panel));
        if let Some(menu) = self.menu
            && let Some(flyout) = OptionalSuite::<sdk::AIPanelFlyoutMenuSuite>::acquire(
                suites.basic,
                sdk::kAIPanelFlyoutMenuSuite,
                sdk::kAIPanelFlyoutMenuSuiteVersion,
            )
        {
            let flyout_suite = flyout.suite;
            call!(flyout_suite.Destroy(menu));
        }
    }
}
