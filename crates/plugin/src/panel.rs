//! Scriptographer's panel: an Illustrator panel whose view holds an `EguiView`, shown and hidden
//! from an item in the Window menu.

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::NSView;

use illustrator_sdk as sdk;

use crate::{
    egui_view::{EguiView, Ui},
    suites::{Suites, call, check},
    unicode::UnicodeString,
};

const TITLE: &str = "Scriptographer";

pub struct Panel {
    panel: sdk::AIPanelRef,
    /// Held so the view lives as long as the panel.
    _view: Retained<EguiView>,
}

/// Adds the Window menu's item for the panel, during startup, as Illustrator requires.
pub fn add_menu_item(
    plugin: sdk::SPPluginRef,
    suites: &Suites,
) -> Result<sdk::AIMenuItemHandle, sdk::ASErr> {
    let menu = suites.menu;
    let text = UnicodeString::new(suites.unicode_string, TITLE);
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
        c"Scriptographer Panel".as_ptr(),
        &mut data,
        0,
        &mut item
    )))?;
    Ok(item)
}

impl Panel {
    pub fn create(plugin: sdk::SPPluginRef, suites: &Suites, ui: Ui) -> Result<Self, sdk::ASErr> {
        let panel_suite = suites.panel;
        let id = UnicodeString::new(suites.unicode_string, "com.scriptographer.panel");
        let title = UnicodeString::new(suites.unicode_string, TITLE);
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
        Ok(Self { panel, _view: view })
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
        self._view.removeFromSuperview();
        call!(panel_suite.Destroy(self.panel));
    }
}

/// The prototype's content: what checks keyboard focus, resizing and drawing in the panel.
pub fn prototype_ui() -> Ui {
    let mut text = String::from("Type here");
    let mut clicks = 0;
    let mut value = 0.5;
    Box::new(move |ui| {
        ui.heading("Scriptographer");
        ui.label(format!(
            "{:.0} × {:.0} pt at {} px/pt",
            ui.max_rect().width(),
            ui.max_rect().height(),
            ui.ctx().pixels_per_point()
        ));
        ui.text_edit_multiline(&mut text);
        if ui.button(format!("Clicked {clicks} times")).clicked() {
            clicks += 1;
        }
        ui.add(egui::Slider::new(&mut value, 0.0..=1.0));
        egui::ScrollArea::vertical().show(ui, |ui| {
            for line in 1..=50 {
                ui.label(format!("Line {line}"));
            }
        });
    })
}
