//! The panels' colours, VectorCraft's theme tokens as Illustrator's UI theme sets them: its
//! panel background, text, border, focus and field colours, and the ones between them.

use egui::Color32;
use illustrator_sdk as sdk;

use crate::suites::{Suites, call};

/// The colours the panels use, by what they're for. Never hard-code a colour in a widget.
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    pub dark: bool,
    pub panel: Color32,
    pub input: Color32,
    pub divider: Color32,
    pub text: Color32,
    pub text_strong: Color32,
    pub text_dim: Color32,
    pub icon: Color32,
    pub icon_disabled: Color32,
    pub edge: Color32,
    pub check: Color32,
    pub tooltip: Color32,
    pub tooltip_text: Color32,
    pub hover: Color32,
    pub tool_active: Color32,
    pub row_selected: Color32,
    pub accent: Color32,
    pub error: Color32,
}

impl Tokens {
    /// The tokens of Illustrator's theme as it is now.
    pub fn read(suites: &Suites) -> Self {
        let theme = suites.ui_theme;
        let color = |component| {
            let mut color = sdk::AIUIThemeColor {
                alpha: 1.0,
                red: 0.0,
                green: 0.0,
                blue: 0.0,
            };
            call!(theme.GetUIThemeColor(
                sdk::AIUIThemeSelector_kAIUIThemeSelectorPanel as i32,
                component,
                &mut color
            ));
            let channel = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
            Color32::from_rgb(
                channel(color.red),
                channel(color.green),
                channel(color.blue),
            )
        };
        let dark = match theme.IsUIThemeDark {
            // SAFETY: the suite comes from Illustrator.
            Some(is_dark) => (unsafe { is_dark() }) != 0,
            None => true,
        };
        let panel = color(sdk::AIUIComponentColor_kAIUIComponentColorBackground);
        let text = color(sdk::AIUIComponentColor_kAIUIComponentColorText);
        let accent = color(sdk::AIUIComponentColor_kAIUIComponentColorFocusRing);
        Self::new(
            dark,
            panel,
            text,
            accent,
            color(sdk::AIUIComponentColor_kAIUIComponentColorBorder),
            color(sdk::AIUIComponentColor_kAIUIComponentColorEditTextBackground),
        )
    }

    /// The tokens between Illustrator's colours.
    fn new(
        dark: bool,
        panel: Color32,
        text: Color32,
        accent: Color32,
        divider: Color32,
        input: Color32,
    ) -> Self {
        let mix = |a: Color32, b: Color32, t: f32| a.lerp_to_gamma(b, t);
        Self {
            dark,
            panel,
            input,
            divider,
            text,
            text_strong: mix(
                text,
                if dark { Color32::WHITE } else { Color32::BLACK },
                0.6,
            ),
            text_dim: mix(text, panel, 0.35),
            // As dim as Illustrator's own panels draw their icons:
            icon: mix(text, panel, 0.35),
            icon_disabled: mix(text, panel, 0.83),
            // The border of a hovered button:
            edge: mix(text, panel, 0.81),
            // Check boxes, as light as Illustrator's in the dark themes, as dark in the light ones:
            check: mix(panel, text, if dark { 0.67 } else { 0.83 }),
            // Illustrator's tooltips are light grey with dark text:
            tooltip: Color32::from_gray(0xc7),
            tooltip_text: Color32::from_gray(0x59),
            hover: mix(panel, text, 0.08),
            tool_active: mix(panel, text, 0.15),
            row_selected: mix(panel, accent, 0.4),
            accent,
            error: if dark {
                Color32::from_rgb(0xe3, 0x48, 0x50)
            } else {
                Color32::from_rgb(0xc9, 0x25, 0x2d)
            },
        }
    }

    /// The tokens the panel's context was last given.
    pub fn get(ctx: &egui::Context) -> Self {
        ctx.data(|data| data.get_temp(egui::Id::NULL))
            .unwrap_or_else(|| {
                Self::new(
                    true,
                    Color32::from_gray(50),
                    Color32::from_gray(220),
                    Color32::from_rgb(0x37, 0x8e, 0xf0),
                    Color32::from_gray(70),
                    Color32::from_gray(40),
                )
            })
    }

    /// Gives `ctx` these tokens, and egui's own widgets the colours they make, when they changed.
    pub fn apply(self, ctx: &egui::Context) {
        if ctx
            .data(|data| data.get_temp::<Self>(egui::Id::NULL))
            .is_some_and(|tokens| tokens == self)
        {
            return;
        }
        let mut visuals = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = self.panel;
        visuals.window_fill = self.panel;
        visuals.extreme_bg_color = self.input;
        visuals.text_edit_bg_color = Some(self.input);
        visuals.override_text_color = Some(self.text);
        visuals.error_fg_color = self.error;
        visuals.selection.bg_fill = self.row_selected;
        visuals.selection.stroke.color = self.text_strong;
        visuals.widgets.noninteractive.bg_stroke.color = self.divider;
        visuals.widgets.inactive.weak_bg_fill = self.tool_active;
        visuals.widgets.hovered.weak_bg_fill = self.hover;
        // Illustrator's buttons: no fill, a thin border, nearly square corners, 20 points high:
        let corners = egui::CornerRadius::same(1);
        for (widget, fill) in [
            (&mut visuals.widgets.inactive, self.panel),
            (&mut visuals.widgets.hovered, self.hover),
            (&mut visuals.widgets.active, self.tool_active),
        ] {
            widget.weak_bg_fill = fill;
            widget.bg_stroke = egui::Stroke::new(1.0, self.edge);
            widget.corner_radius = corners;
            widget.expansion = 0.0;
        }
        ctx.set_visuals(visuals);
        ctx.all_styles_mut(|style| {
            // Tooltips and the rest show and go at once, as Illustrator's:
            style.animation_time = 0.0;
            style.spacing.interact_size.y = 20.0;
        });
        ctx.data_mut(|data| data.insert_temp(egui::Id::NULL, self));
    }
}

impl PartialEq for Tokens {
    fn eq(&self, other: &Self) -> bool {
        (
            self.dark,
            self.panel,
            self.text,
            self.accent,
            self.divider,
            self.input,
        ) == (
            other.dark,
            other.panel,
            other.text,
            other.accent,
            other.divider,
            other.input,
        )
    }
}
