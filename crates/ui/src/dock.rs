//! egui_dock layout for the editor.
//!
//! Replaces the fixed SidePanel/CentralPanel layout with a dock tree
//! the user can rearrange: tabs can be dragged between zones, zones
//! can be split horizontally or vertically, and the arrangement
//! persists in AppSettings (Session 4).
//!
//! During the migration (Session 2) every tab renders a placeholder.
//! Session 3 moves the real panels into `AppTabViewer::ui`.

use eframe::egui;
use egui_dock::{DockState, NodeIndex, TabViewer};

use crate::i18n_helper::tr;
use crate::theme::tokens::{elev, radius};

/// One panel that can live anywhere in the dock tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    // Asset browser tabs (six of them, all starting in the left zone).
    #[default]
    AssetMedia,
    AssetTransitions,
    AssetEffects,
    AssetFilters,
    AssetText,
    AssetTemplates,
    AssetPlugins,
    AssetSfx,
    AssetStickers,
    AssetFrames,
    // Standalone editor panels.
    Preview,
    Properties,
    Timeline,
    MasterChain,
    MultiCam,
}

impl Tab {
    /// Every panel the editor can put in a zone.
    ///
    /// `Preview` and `Timeline` are in the list because a zone can show
    /// them -- the fixed frame puts them in the centre and along the
    /// bottom, but nothing stops someone putting a second timeline in a
    /// side column, and refusing would be an arbitrary limit.
    pub fn all() -> [Self; 15] {
        [
            Self::AssetMedia,
            Self::AssetTransitions,
            Self::AssetEffects,
            Self::AssetFilters,
            Self::AssetText,
            Self::AssetTemplates,
            Self::AssetPlugins,
            Self::AssetSfx,
            Self::AssetStickers,
            Self::AssetFrames,
            Self::Preview,
            Self::Properties,
            Self::Timeline,
            Self::MasterChain,
            Self::MultiCam,
        ]
    }

    /// Icon for the zone picker. Asset tabs already have one; the
    /// standalone panels need a stand-in, and the closest thing to a
    /// spare glyph is used rather than inventing a parallel set.
    pub fn icon(self) -> &'static str {
        match self {
            Self::AssetMedia => crate::panels::asset_browser::AssetTab::Media.icon(),
            Self::AssetTransitions => crate::panels::asset_browser::AssetTab::Transitions.icon(),
            Self::AssetEffects => crate::panels::asset_browser::AssetTab::Effects.icon(),
            Self::AssetFilters => crate::panels::asset_browser::AssetTab::Filters.icon(),
            Self::AssetText => crate::panels::asset_browser::AssetTab::Text.icon(),
            Self::AssetTemplates => crate::panels::asset_browser::AssetTab::Templates.icon(),
            Self::AssetPlugins => crate::panels::asset_browser::AssetTab::Plugins.icon(),
            Self::AssetSfx => crate::panels::asset_browser::AssetTab::Sfx.icon(),
            Self::AssetStickers => crate::panels::asset_browser::AssetTab::Stickers.icon(),
            Self::AssetFrames => crate::panels::asset_browser::AssetTab::Frames.icon(),
            Self::Preview => "🎞",
            Self::Properties => "⚙",
            Self::Timeline => "⏱",
            Self::MasterChain => "🎚",
            Self::MultiCam => "📷",
        }
    }

    /// FTL key for the tab title.
    pub fn title_key(&self) -> &'static str {
        match self {
            Self::AssetMedia => "asset-tab-media",
            Self::AssetTransitions => "asset-tab-transitions",
            Self::AssetEffects => "asset-tab-effects",
            Self::AssetFilters => "asset-tab-filters",
            Self::AssetText => "asset-tab-text",
            Self::AssetTemplates => "asset-tab-templates",
            Self::AssetPlugins => "asset-tab-plugins",
            Self::AssetSfx => "asset-tab-sfx",
            Self::Preview => "dock-tab-preview",
            Self::AssetStickers => "asset-tab-stickers",
            Self::AssetFrames => "asset-tab-frames",
            Self::Properties => "props-heading",
            Self::Timeline => "dock-tab-timeline",
            Self::MasterChain => "dock-tab-master",
            Self::MultiCam => "dock-tab-multicam",
        }
    }
}

impl Tab {
    /// The asset tab this panel renders, for the ones that are asset tabs.
    ///
    /// Added with the Stickers tab, which shipped unreachable: `Tab::all()`
    /// is what the zone picker lists, and adding to `AssetTab` alone left
    /// the feature with no way to open it.
    pub fn asset_tab(self) -> Option<crate::panels::asset_browser::AssetTab> {
        use crate::panels::asset_browser::AssetTab;
        Some(match self {
            Self::AssetMedia => AssetTab::Media,
            Self::AssetTransitions => AssetTab::Transitions,
            Self::AssetEffects => AssetTab::Effects,
            Self::AssetFilters => AssetTab::Filters,
            Self::AssetText => AssetTab::Text,
            Self::AssetTemplates => AssetTab::Templates,
            Self::AssetPlugins => AssetTab::Plugins,
            Self::AssetSfx => AssetTab::Sfx,
            Self::AssetStickers => AssetTab::Stickers,
            Self::AssetFrames => AssetTab::Frames,
            Self::Preview
            | Self::Properties
            | Self::Timeline
            | Self::MasterChain
            | Self::MultiCam => return None,
        })
    }
}

/// Starting layout: assets left, preview / timeline centre, properties
/// right. The user can move anything anywhere.
///
///   ┌───────┬──────────────────┬────────┐
///   │       │     Preview      │        │
///   │Assets ├──────────────────┤ Props  │
///   │       │     Timeline     │        │
///   └───────┴──────────────────┴────────┘
pub fn default_dock_state() -> DockState<Tab> {
    let mut state = DockState::new(vec![Tab::Preview]);
    let surface = state.main_surface_mut();

    // Root: [Preview]. Split right: [Preview] | [Properties].
    let [center, _right] = surface.split_right(
        NodeIndex::root(),
        0.78,
        vec![Tab::Properties, Tab::MasterChain, Tab::MultiCam],
    );

    // Center: split vertically into Preview (top) + Timeline (bottom).
    let [center, _bottom] = surface.split_below(center, 0.62, vec![Tab::Timeline]);

    // Center: split left so Assets take the left zone.
    let [_left, _center] = surface.split_left(
        center,
        0.24,
        vec![
            Tab::AssetMedia,
            Tab::AssetTransitions,
            Tab::AssetEffects,
            Tab::AssetFilters,
            Tab::AssetText,
            Tab::AssetTemplates,
            Tab::AssetPlugins,
            Tab::AssetSfx,
            Tab::AssetStickers,
            Tab::AssetFrames,
        ],
    );

    state
}

/// Alternative layouts available from View → Layout. The classic
/// one is `default_dock_state`; the others place Timeline at the
/// root level so it always spans the full window width and cannot
/// be dragged into a mid-column by accident.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutPreset {
    Classic,
    WideTimeline,
    TimelineFocus,
    PreviewFocus,
    Basic,
}

impl LayoutPreset {
    pub fn all() -> [Self; 5] {
        [
            Self::Classic,
            Self::WideTimeline,
            Self::TimelineFocus,
            Self::PreviewFocus,
            Self::Basic,
        ]
    }
    pub fn label_key(&self) -> &'static str {
        match self {
            Self::Classic => "menu-view-layout-classic",
            Self::WideTimeline => "menu-view-layout-wide-timeline",
            Self::TimelineFocus => "menu-view-layout-timeline-focus",
            Self::PreviewFocus => "menu-view-layout-preview-focus",
            Self::Basic => "menu-view-layout-basic",
        }
    }

    /// Stable id written to `AppSettings::layout_preset`.
    ///
    /// These strings outlive the enum: a preset picked in one release has
    /// to still resolve in the next one, so renaming a variant must not
    /// change its id. Unknown ids resolve to `None` rather than to some
    /// arbitrary preset -- a layout the user cannot recognise appearing
    /// after an upgrade is worse than the built-in starting one.
    pub fn id(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::WideTimeline => "wide-timeline",
            Self::TimelineFocus => "timeline-focus",
            Self::PreviewFocus => "preview-focus",
            Self::Basic => "basic",
        }
    }

    /// Resolve a stored id back to a preset.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().into_iter().find(|p| p.id() == id)
    }
}

/// Build one of the alternative editor layouts.
///
/// All non-classic presets share this shape:
///
///   ┌─────────────────────────┬────────┐
///   │  Assets | Preview       │ Props  │
///   ├─────────────────────────┴────────┤
///   │  Timeline (full width)           │
///   └──────────────────────────────────┘
///
/// so Timeline is a root-level split and always spans the window.
pub fn preset_dock_state(preset: LayoutPreset) -> DockState<Tab> {
    if matches!(preset, LayoutPreset::Classic) {
        return default_dock_state();
    }

    // Basic: the simplest layout -- preview and timeline only.
    // Assets and properties are still reachable through the tab picker.
    if matches!(preset, LayoutPreset::Basic) {
        let mut state = DockState::new(vec![Tab::Preview]);
        let surface = state.main_surface_mut();
        let [_preview, _timeline] =
            surface.split_below(NodeIndex::root(), 0.60, vec![Tab::Timeline]);
        return state;
    }

    let timeline_fraction = match preset {
        LayoutPreset::WideTimeline => 0.35,
        LayoutPreset::TimelineFocus => 0.50,
        LayoutPreset::PreviewFocus => 0.20,
        LayoutPreset::Basic => unreachable!(),
        LayoutPreset::Classic => unreachable!(),
    };

    // Root: [top-row] over [Timeline]
    let mut state = DockState::new(vec![Tab::Preview]);
    let surface = state.main_surface_mut();
    let [top, _timeline] =
        surface.split_below(NodeIndex::root(), timeline_fraction, vec![Tab::Timeline]);

    // top-row: [assets | preview] | [props]
    let [center, _props] = surface.split_right(top, 0.78, vec![Tab::Properties]);

    // center: assets | preview
    let [_assets, _preview] = surface.split_left(
        center,
        0.24,
        vec![
            Tab::AssetMedia,
            Tab::AssetTransitions,
            Tab::AssetEffects,
            Tab::AssetFilters,
            Tab::AssetText,
            Tab::AssetTemplates,
            Tab::AssetPlugins,
            Tab::AssetSfx,
            Tab::AssetStickers,
            Tab::AssetFrames,
        ],
    );

    state
}

/// Bridge between egui_dock and `CapRustApp`. Session 3 will fill in
/// the real per-tab `ui()` calls; for now every tab renders a
/// placeholder so the layout itself can be tested.
pub struct AppTabViewer<'a> {
    pub app: &'a mut crate::app::CapRustApp,
}

impl<'a> TabViewer for AppTabViewer<'a> {
    type Tab = Tab;

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        tr(tab.title_key()).into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        match tab {
            Tab::Preview => {
                self.app.render_preview_panel(ui);
            }
            Tab::Timeline => {
                self.app.render_timeline_panel(ui);
            }
            Tab::MasterChain => {
                self.app.render_master_chain_panel(ui);
            }
            Tab::MultiCam => {
                self.app.render_multicam_panel(ui);
            }
            Tab::Properties => {
                self.app.render_properties_panel(ui);
            }
            Tab::AssetMedia => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Media);
            }
            Tab::AssetTransitions => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Transitions);
            }
            Tab::AssetEffects => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Effects);
            }
            Tab::AssetFilters => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Filters);
            }
            Tab::AssetText => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Text);
            }
            Tab::AssetTemplates => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Templates);
            }
            Tab::AssetPlugins => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Plugins);
            }
            Tab::AssetSfx => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Sfx);
            }
            Tab::AssetStickers => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Stickers);
            }
            Tab::AssetFrames => {
                self.app
                    .render_assets_panel(ui, crate::panels::asset_browser::AssetTab::Frames);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Material-style egui_dock theme
// ---------------------------------------------------------------------------

/// Build an egui_dock [`Style`] that matches the app's Material-ish
/// design language: no full-width tab bar fill, accent-tinted active
/// tab, 1px hairline under the active label, transparent hover with
/// a subtle accent wash. Colors come from [`Theme`], so switching to
/// light mode or changing the accent updates the dock too.
pub fn material_style(ctx: &egui::Context, theme: &crate::theme::Theme) -> egui_dock::Style {
    let mut style = egui_dock::Style::from_egui(ctx.style().as_ref());
    let visuals = ctx.style().visuals.clone();
    let accent = theme.accent_color();
    let panel_fill = visuals.panel_fill;
    let hairline = egui::Color32::from_gray(58);
    let hover_text = egui::Color32::from_gray(225);

    // Outer surface: slight rounding, 1px hairline border. The radius
    // now comes from the same token as every other card in the app.
    style.main_surface_border_rounding = radius::cr(radius::LG);
    style.main_surface_border_stroke = egui::Stroke::new(elev::STROKE_HAIRLINE, hairline);
    style.dock_area_padding = None;

    // Tab bar: darker than the panel body so the strip reads as
    // a separate surface from the content below it.
    style.tab_bar.bg_fill = panel_fill.gamma_multiply(0.72);
    style.tab_bar.height = 30.0;
    style.tab_bar.corner_radius = egui::CornerRadius::ZERO;
    // A dim accent line under the tab strip ties the dock to whatever
    // accent the user picked, without changing tab hit areas or layout.
    style.tab_bar.hline_color = accent.gamma_multiply(0.45);
    style.tab_bar.fill_tab_bar = false;
    style.tab_bar.show_scroll_bar_on_overflow = false;

    // Active tab: strong accent fill, high-contrast label. Text
    // color comes from the accent's luminance so any user-chosen
    // accent keeps a readable label (white on dark accents,
    // near-black on bright ones).
    let active_bg = accent;
    style.tab.active.bg_fill = active_bg;
    style.tab.active.text_color = crate::theme::Theme::contrast_on(active_bg);
    style.tab.active.outline_color = egui::Color32::TRANSPARENT;
    style.tab.active_with_kb_focus = style.tab.active.clone();

    // Inactive tab: transparent background, slightly brighter
    // muted text so it stands against the darker tab bar.
    style.tab.inactive.bg_fill = egui::Color32::TRANSPARENT;
    style.tab.inactive.text_color = egui::Color32::from_gray(185);
    style.tab.inactive.outline_color = egui::Color32::TRANSPARENT;

    // Hover: light accent wash, brighter text.
    style.tab.hovered.bg_fill = accent.gamma_multiply(0.18);
    style.tab.hovered.text_color = hover_text;
    style.tab.hovered.outline_color = egui::Color32::TRANSPARENT;

    // Active tab in a zone WITHOUT keyboard focus (e.g. the user
    // just clicked the timeline): egui_dock applies `tab.focused`
    // here. Keep the accent background so the user can still tell
    // which tab is selected; dim it 55% so it reads as "active
    // but not in focus right now" rather than disappearing into
    // the tab strip.
    let dimmed_bg = active_bg.gamma_multiply(0.55);
    let mut active_dim = style.tab.active.clone();
    active_dim.bg_fill = dimmed_bg;
    active_dim.text_color = crate::theme::Theme::contrast_on(dimmed_bg);

    style.tab.focused = active_dim.clone();
    style.tab.focused_with_kb_focus = active_dim;

    // Inactive tab with keyboard focus: same as plain inactive
    // so keyboard focus does not draw a distracting ring.
    style.tab.inactive_with_kb_focus = style.tab.inactive.clone();

    // Tab body: same panel background as the rest of the editor.
    style.tab.tab_body.bg_fill = panel_fill;
    style.tab.tab_body.stroke = egui::Stroke::NONE;

    // Close button: subtle grey, brightens on hover of the tab.
    style.buttons.close_tab_color = egui::Color32::from_gray(150);
    style.buttons.close_tab_active_color = egui::Color32::from_gray(230);
    style.buttons.close_tab_bg_fill = egui::Color32::TRANSPARENT;

    style
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    /// A preset id has to outlive the enum variant it came from. If a
    /// rename changed the stored string, a user who picked "wide
    /// timeline" would silently get a different layout -- or, worse, a
    /// fallback -- the next time they opened the app.
    #[test]
    fn preset_ids_are_stable_strings() {
        let ids: Vec<&str> = LayoutPreset::all().iter().map(|p| p.id()).collect();
        assert_eq!(
            ids,
            [
                "classic",
                "wide-timeline",
                "timeline-focus",
                "preview-focus",
                "basic"
            ]
        );
    }

    #[test]
    fn every_preset_resolves_back_from_its_id() {
        for p in LayoutPreset::all() {
            assert_eq!(LayoutPreset::from_id(p.id()), Some(p));
        }
    }

    /// An id from a preset that no longer exists must not resolve to
    /// some other layout. Falling through to `None` lets the caller keep
    /// the user's saved tree instead of silently rearranging the editor.
    #[test]
    fn an_unknown_preset_id_resolves_to_nothing() {
        assert_eq!(LayoutPreset::from_id("cinerama"), None);
        assert_eq!(LayoutPreset::from_id(""), None);
    }

    /// Two presets must not share an id, or picking one would tick both.
    #[test]
    fn preset_ids_are_unique() {
        let mut ids: Vec<&str> = LayoutPreset::all().iter().map(|p| p.id()).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len());
    }

    /// Each preset has to produce a different tree, otherwise the picker
    /// offers four names for one layout.
    #[test]
    fn presets_produce_distinct_trees() {
        let mut seen: Vec<String> = Vec::new();
        for p in LayoutPreset::all() {
            let json = serde_json::to_string(&preset_dock_state(p)).expect("tree serialises");
            assert!(!seen.contains(&json), "{p:?} duplicates another preset");
            seen.push(json);
        }
    }

    /// Classic is what a fresh install gets, so it must be the same tree
    /// the app falls back to when there is nothing saved.
    #[test]
    fn classic_is_the_starting_tree() {
        let a = serde_json::to_string(&preset_dock_state(LayoutPreset::Classic)).unwrap();
        let b = serde_json::to_string(&default_dock_state()).unwrap();
        assert_eq!(a, b);
    }

    /// Every asset tab needs a panel that can host it, and the zone
    /// picker only lists `Tab::all()`. These are two enums that mirror
    /// each other and nothing asserted that, so Stickers shipped with a
    /// green build, green tests, and no way to reach it from the editor.
    #[test]
    fn every_asset_tab_has_a_panel_that_can_host_it() {
        use crate::panels::asset_browser::AssetTab;
        let missing: Vec<&str> = AssetTab::all()
            .iter()
            .filter(|at| !Tab::all().iter().any(|t| t.asset_tab() == Some(**at)))
            .map(|at| at.label())
            .collect();
        assert!(
            missing.is_empty(),
            "asset tabs with no dock Tab, so unreachable from the zone picker: {missing:?}"
        );
    }

    /// And the reverse: a panel the picker offers must resolve to a real
    /// asset tab, or clicking it renders nothing.
    #[test]
    fn every_asset_panel_resolves_back_to_a_tab() {
        for t in Tab::all() {
            if let Some(at) = t.asset_tab() {
                assert!(
                    crate::panels::asset_browser::AssetTab::all().contains(&at),
                    "{t:?} maps to an AssetTab that is not in all()"
                );
            }
        }
    }
}
