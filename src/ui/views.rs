//! Page layouts. State changes live in the parent module.

use super::icons::{self, Icon};
use super::picker::{ColorPicker, PickerInput};
use super::widgets::*;
use super::*;

/// Name, symbol, and text width of the tabs in Settings.
const SETTINGS_TABS: [(&str, Icon, f64); 3] = [
    ("General", Icon::Tune, 48.0),
    ("Customization", Icon::Palette, 89.0),
    ("Data", Icon::Database, 29.0),
];
/// Name, symbol, and text width of the tabs in Automations.
const AUTOMATION_TABS: [(&str, Icon, f64); 3] = [
    ("Toggles", Icon::Refresh, 48.0),
    ("Presets", Icon::Star, 48.0),
    ("Windows Events", Icon::Window, 102.0),
];
/// Height of the accent and tray icon buttons.
const SWATCH: f64 = 40.0;

/// Height shared by the app picker and its square Browse button.
const FIELD_HEIGHT: f64 = 32.0;

impl SamsungCompanion {
    pub(super) fn content_width(&self) -> f64 {
        layout::content_width(self.window_width, self.pane_open)
    }

    pub(super) fn page_view(&self, ctx: &Ctx) -> View {
        match self.page {
            Page::Dashboard => self.dashboard_page(ctx),
            Page::Devices => self.devices_page(ctx),
            Page::Protection => self.protection_page(ctx),
            Page::Automation => self.automation_page(ctx),
            Page::Diagnostics => self.diagnostics_page(ctx),
            Page::Settings => self.settings_page(ctx),
        }
    }

    // --------------------------------------------------------- Dashboard

    fn dashboard_page(&self, ctx: &Ctx) -> View {
        let mut items = vec![page_header("Dashboard", &self.status)];
        if !self.settings_writable {
            items.push(card(stack(vec![
                strong("Settings are not writable").into(),
                dim("Changes made in this session will not be saved to disk."),
            ])));
        }

        // Left: the TVs, with only the controls used most.
        let mut tvs = vec![Border::new().height(24.0).content(group_title("TV")).into()];
        if self.settings.devices.is_empty() {
            tvs.push(card(stack_spaced(
                12.0,
                vec![
                    strong("No TVs yet").into(),
                    dim("Add the Samsung TV you use as a monitor."),
                    command(ctx, Icon::Add, "Add TV", Some(ButtonStyle::Accent), true, Message::OpenDeviceDialog(None)),
                ],
            )));
        }
        let wide = self.content_width() >= 1000.0;
        // The chosen TV, or the first; it fills its column, so both columns
        // end at the same line.
        let fill = wide;
        let shown = self
            .dashboard_device
            .as_deref()
            .and_then(|id| self.device_by_id(id))
            .or_else(|| self.settings.devices.first());
        if let Some(device) = shown {
            tvs.push(self.dashboard_tv(ctx, device, fill));
        }

        // Fixed heights on the right, so the list shows whole presets only
        // and both columns end on the same line.
        const TITLE: f64 = 24.0;
        const GAP: f64 = CARD_GAP;
        const ROW: f64 = 76.0;
        const PRESET: f64 = 66.0;
        const PRESET_GAP: f64 = CARD_GAP;
        /// Presets in view; the others scroll. The page keeps one size.
        const SHOWN: f64 = 3.0;
        let title = |text: &str| -> View { Border::new().height(TITLE).content(group_title(text)).into() };

        // Right, on top: two rows as on the Protection page, one control
        // each: the switch with what keeps the TV on, then the start.
        let row = |name: &str, description: String, control: View| -> View {
            Border::new()
                .height(ROW)
                .content(card(split_row(
                    stack_spaced(
                        2.0,
                        vec![
                            TextBlock::new().text(name).max_lines(1).into(),
                            middle_dim(description)
                                .max_lines(1)
                                .text_trimming(TextTrimming::CharacterEllipsis)
                                .into(),
                        ],
                    ),
                    control,
                )))
                .into()
        };
        let protection = stack_spaced(
            GAP,
            vec![
                row(
                    "Protect when the PC is idle",
                    self.dashboard_protection_status(),
                    switch(
                        "Protect when the PC is idle",
                        self.settings.protection.enabled,
                        ctx.callback(Message::ProtectionEnabledChanged),
                    ),
                ),
                if self.previewing || self.protecting {
                    row(
                        "The screens are black",
                        "Any mouse movement or key press ends it.".into(),
                        command(ctx, Icon::Pause, "Stop", None, self.previewing, Message::PreviewProtection(false)),
                    )
                } else {
                    row(
                        "Turn the screens black now",
                        "Until the mouse moves or a key is pressed.".into(),
                        command(ctx, Icon::Play, "Start now", None, true, Message::PreviewProtection(true)),
                    )
                },
            ],
        );

        // Right, below: three whole presets; the others scroll.
        let fixed = TITLE + GAP + ROW + GAP + ROW + GAP + TITLE + GAP;
        let list_height = SHOWN * (PRESET + PRESET_GAP) - PRESET_GAP;
        let presets: Vec<&settings::Preset> =
            self.settings.presets.iter().filter(|preset| preset.kind == settings::PRESET).collect();
        let list: View = if presets.is_empty() {
            card(dim("No presets yet. Add them on the Automations page."))
        } else {
            stack_spaced(
                PRESET_GAP,
                presets
                    .into_iter()
                    .map(|preset| Border::new().height(PRESET).content(self.quick_preset(ctx, preset)).into())
                    .collect(),
            )
        };
        let list: View = ScrollViewer::new()
            .height(list_height)
            .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .content(list)
            .into();

        if wide {
            let right = stack_spaced(GAP, vec![title("Protection"), protection, title("Presets"), list]);
            let left: View = if fill {
                let mut tvs = tvs;
                let tv = tvs.pop().unwrap_or_else(View::empty);
                Grid::new()
                    .rows([GridLength::Pixel(TITLE), GridLength::STAR])
                    .row_spacing(GAP)
                    .children((
                        Border::new().grid_row(0).content(group_title("TV")),
                        Border::new().grid_row(1).content(tv),
                    ))
                    .into()
            } else {
                stack(tvs)
            };
            items.push(
                Grid::new()
                    .height(fixed + list_height)
                    .columns([GridLength::STAR, GridLength::STAR])
                    .column_spacing(GAP)
                    .children((
                        Border::new()
                            .grid_column(0)
                            .vertical_alignment(if fill { VerticalAlignment::Stretch } else { VerticalAlignment::Top })
                            .content(left),
                        Border::new().grid_column(1).vertical_alignment(VerticalAlignment::Top).content(right),
                    ))
                    .into(),
            );
        } else {
            items.push(stack(tvs));
            items.push(stack(vec![group_title("Protection"), protection]));
            items.push(stack(vec![group_title("Presets"), list]));
        }
        stack(items)
    }

    /// In brief: whether protection is on, and what keeps each chosen screen on.
    fn dashboard_protection_status(&self) -> String {
        let state = &self.protection_state;
        let chosen: Vec<&idle::ScreenState> = state.screens.iter().filter(|screen| screen.chosen).collect();
        if self.previewing || self.protecting {
            return "Protecting now.".into();
        }
        if !self.settings.protection.enabled {
            return "Off: the screens stay on when the PC is idle.".into();
        }
        if chosen.is_empty() {
            return "No screen chosen. Choose one on the Protection page.".into();
        }
        let remaining = state.timeout.saturating_sub(state.idle_for).as_secs();
        chosen
            .iter()
            .map(|screen| match &screen.paused {
                Some(reason) => format!("{} stays on: {reason}.", screen.screen.name),
                None => format!(
                    "Nothing keeps {} on. It turns black after {} without input ({}:{:02} left).",
                    screen.screen.name,
                    duration_text(self.settings.protection.idle_seconds()),
                    remaining / 60,
                    remaining % 60
                ),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A TV on the Dashboard: its name and state, then Brightness, Game mode,
    /// Peak brightness, Contrast enhancer and Energy saving.
    /// With `fill`, the card takes all the height it gets and spreads the
    /// controls evenly over it.
    fn dashboard_tv(&self, ctx: &Ctx, device: &settings::Device, fill: bool) -> View {
        let busy = self.device_busy.contains(&device.id);
        let paired = self.credentials.ip_tokens.contains_key(&device.id);
        let state = self.tv_state.get(&device.id).cloned().unwrap_or_default();
        let known = self.tv_state.contains_key(&device.id);
        let on = state.power_on == Some(true);
        let standby = !state.offline && state.power_on == Some(false);
        let (status, color) = if busy {
            ("Working…", Color::rgb(0x60, 0xA5, 0xFA))
        } else if !known {
            ("Checking", Color::rgb(0x9C, 0xA3, 0xAF))
        } else if state.offline {
            ("Offline", Color::rgb(0x9C, 0xA3, 0xAF))
        } else if on {
            ("On", Color::rgb(0x22, 0xC5, 0x5E))
        } else if standby {
            ("Standby", Color::rgb(0xF5, 0x9E, 0x0B))
        } else {
            ("Unknown", Color::rgb(0x9C, 0xA3, 0xAF))
        };
        // The list of TVs, then power for the one shown.
        let picker: View = ComboBox::new()
            .automation_name("TV")
            .width(CONTROL_WIDTH)
            .items_source(self.settings.devices.iter().map(|device| device.name.clone()).collect::<Vec<_>>())
            .selected_index(self.settings.devices.iter().position(|item| item.id == device.id))
            .on_selection_changed(ctx.callback(Message::DashboardDeviceChosen))
            .into();
        let power = KeyedView::new(
            u64::from(on),
            command(
                ctx,
                Icon::Power,
                if on { "Turn off" } else { "Turn on" },
                accent_if(!on),
                !busy && known,
                Message::TestDevice(device.id.clone(), DeviceAction::TogglePower),
            ),
        );
        let header = horizontal(
            10.0,
            vec![
                picker,
                StackPanel::new().keyed_children([power]).into(),
                Border::new()
                    .width(8.0)
                    .height(8.0)
                    .corner_radius(4.0)
                    .background(Brush::Solid(color))
                    .vertical_alignment(VerticalAlignment::Center)
                    .into(),
                middle(status).font_size(13.0).into(),
            ],
        );
        let body: View = if !paired {
            dim("Not paired. Pair it on the Devices page.")
        } else if state.offline {
            dim(if device.mac.is_empty() {
                "Not reachable. Add its MAC address on the Devices page to wake it with Wake-on-LAN."
            } else {
                "Not reachable. Turn on wakes it with Wake-on-LAN."
            })
        } else if !(on || standby) {
            View::empty()
        } else {
            let field = |name: &str, control: View| -> View {
                stack_spaced(6.0, vec![middle_dim(name).font_size(13.0).into(), control])
            };
            let backlight = self
                .backlight_target
                .get(&device.id)
                .copied()
                .or(state.backlight)
                .map(i64::from);
            let id = device.id.clone();
            let brightness = field(
                "Brightness",
                Grid::new()
                    .columns([GridLength::STAR, GridLength::Pixel(36.0)])
                    .column_spacing(8.0)
                    .height(BAR_HEIGHT)
                    .children((
                        Border::new().grid_column(0).vertical_alignment(VerticalAlignment::Center).content(
                            Slider::new()
                                .minimum(0.0)
                                .maximum(f64::from(ipcontrol::BACKLIGHT_MAX))
                                .step_frequency(1.0)
                                .value(backlight.unwrap_or(0) as f64)
                                .is_enabled(on && backlight.is_some())
                                .automation_name("Brightness")
                                .on_value_changed(ctx.callback(move |value| Message::BacklightChanged(id.clone(), value))),
                        ),
                        Border::new().grid_column(1).vertical_alignment(VerticalAlignment::Center).content(
                            strong(backlight.filter(|_| on).map_or_else(|| "–".to_string(), |value| value.to_string()))
                                .font_size(14.0)
                                .horizontal_alignment(HorizontalAlignment::Right),
                        ),
                    ))
                    .into(),
            );
            let [_, choices @ ..] = ipcontrol::PICTURE_OPTIONS;
            let mut parts = vec![brightness];
            parts.extend(choices.into_iter().map(|setting| self.picture_choice(ctx, device, setting, on)));
            if !on {
                parts.push(middle_dim("These settings can be changed while the TV is on.").font_size(13.0).into());
            }
            if fill {
                let count = parts.len();
                Grid::new()
                    .rows(vec![GridLength::STAR; count])
                    .keyed_children(
                        parts
                            .into_iter()
                            .enumerate()
                            .map(|(index, part)| {
                                KeyedView::new(
                                    index as u64,
                                    Border::new()
                                        .grid_row(index as i32)
                                        .vertical_alignment(VerticalAlignment::Center)
                                        .content(part),
                                )
                            })
                            .collect::<Vec<_>>(),
                    )
                    .into()
            } else {
                stack_spaced(16.0, parts)
            }
        };
        card(
            Grid::new()
                .rows([GridLength::Auto, if fill { GridLength::STAR } else { GridLength::Auto }])
                .row_spacing(16.0)
                .children((
                    Border::new().grid_row(0).content(header),
                    Border::new().grid_row(1).content(body),
                ))
                .into(),
        )
    }

    /// A picture choice as a bar with all its values, as on the Devices page.
    fn picture_choice(&self, ctx: &Ctx, device: &settings::Device, setting: ipcontrol::PictureSetting, on: bool) -> View {
        let current = self
            .picture
            .get(&device.id)
            .and_then(|picture| picture.get(setting.field))
            .and_then(|value| value.as_str());
        let options: Vec<(String, String)> = match setting.kind {
            ipcontrol::PictureKind::Choice([]) => ipcontrol::picture_modes(current.unwrap_or_default()),
            ipcontrol::PictureKind::Choice(values) => values
                .iter()
                .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
                .collect(),
            ipcontrol::PictureKind::Level(..) => Vec::new(),
        };
        let selected = current.and_then(|current| options.iter().position(|(value, _)| value == current));
        let items = options
            .into_iter()
            .enumerate()
            .map(|(index, (_, label))| (label, Message::PictureChosen(device.id.clone(), setting.field, Some(index))))
            .collect();
        stack_spaced(
            6.0,
            vec![
                middle_dim(setting.label).font_size(13.0).into(),
                option_bar(ctx, setting.label, items, selected, on && current.is_some()),
            ],
        )
    }
    /// A preset on the Dashboard: its name, its shortcut, and the button
    /// that applies it.
    fn quick_preset(&self, ctx: &Ctx, preset: &settings::Preset) -> View {
        let toggle = preset.kind == settings::TOGGLE;
        let busy = self.preset_busy.contains(&preset.id);
        let shortcut: View = match (&preset.hotkey, preset.enabled) {
            (Some(hotkey), true) => key_caps(hotkeys::describe(hotkey)),
            (Some(_), false) => middle_dim("Shortcut off").into(),
            (None, _) => middle_dim("No shortcut").into(),
        };
        let run = command(
            ctx,
            if toggle { Icon::Refresh } else { Icon::Play },
            if busy {
                "Working…"
            } else if toggle {
                "Toggle"
            } else {
                "Apply"
            },
            None,
            !busy && self.device_by_id(&preset.device).is_some(),
            Message::RunPreset(preset.id.clone()),
        );
        // Names in a column of their own, so the shortcuts line up.
        card(
            Grid::new()
                .columns([GridLength::Pixel(160.0), GridLength::STAR, GridLength::Auto])
                .column_spacing(12.0)
                .children((
                    cell(0, strong(preset.name.clone()).max_lines(1)),
                    cell(1, shortcut),
                    cell(2, run),
                )),
        )
    }
    // ----------------------------------------------------------- Devices

    fn devices_page(&self, ctx: &Ctx) -> View {
        let count = self.settings.devices.len();
        let add = command(
            ctx,
            Icon::Add,
            "Add TV",
            Some(ButtonStyle::Accent),
            true,
            Message::OpenDeviceDialog(None),
        );
        let mut items = vec![page_header_with(&format!("Devices ({count})"), &self.status, add)];
        if self.settings.devices.is_empty() {
            items.push(card(
                Grid::new()
                    .columns([GridLength::Auto, GridLength::STAR])
                    .column_spacing(16.0)
                    .children((
                        cell(0, sized_icon(Icon::Tv, 32.0)),
                        cell(
                            1,
                            stack_spaced(
                                2.0,
                                vec![
                                    strong("No TVs yet").into(),
                                    dim("Add the Samsung TV you use as a monitor."),
                                ],
                            ),
                        ),
                    )),
            ));
            return stack(items);
        }
        for device in &self.settings.devices {
            items.push(self.device_card(ctx, device));
        }
        stack(items)
    }

    fn device_card(&self, ctx: &Ctx, device: &settings::Device) -> View {
        let busy = self.device_busy.contains(&device.id);
        let paired = self.credentials.ip_tokens.contains_key(&device.id);
        let state = self.tv_state.get(&device.id).cloned().unwrap_or_default();
        let known = self.tv_state.contains_key(&device.id);
        let on = state.power_on == Some(true);
        let standby = !state.offline && state.power_on == Some(false);
        let (status, color) = if busy && !paired {
            ("Pairing", Color::rgb(0x60, 0xA5, 0xFA))
        } else if busy {
            ("Working…", Color::rgb(0x60, 0xA5, 0xFA))
        } else if !known {
            ("Checking", Color::rgb(0x9C, 0xA3, 0xAF))
        } else if state.offline {
            ("Offline", Color::rgb(0x9C, 0xA3, 0xAF))
        } else if on {
            ("On", Color::rgb(0x22, 0xC5, 0x5E))
        } else if standby {
            ("Standby", Color::rgb(0xF5, 0x9E, 0x0B))
        } else {
            ("Unknown", Color::rgb(0x9C, 0xA3, 0xAF))
        };
        let picture_mode = self
            .picture
            .get(&device.id)
            .and_then(|picture| picture.get(ipcontrol::PICTURE_MODE.field))
            .and_then(|value| value.as_str())
            .map(|current| {
                ipcontrol::picture_modes(current)
                    .into_iter()
                    .find(|(value, _)| value == current)
                    .map_or_else(|| current.to_string(), |(_, label)| label)
            });

        // A small 16:9 screen with what the TV shows now.
        let screen_lines: Vec<View> = if on {
            let mut lines = vec![strong(state.input.as_deref().map_or_else(|| "On".to_string(), input_name))
                .font_size(17.0)
                .horizontal_alignment(HorizontalAlignment::Center)
                .into()];
            if let Some(mode) = picture_mode {
                lines.push(middle_dim(mode).font_size(12.0).horizontal_alignment(HorizontalAlignment::Center).into());
            }
            lines
        } else {
            vec![middle_dim(if known { status } else { "" })
                .font_size(12.0)
                .horizontal_alignment(HorizontalAlignment::Center)
                .into()]
        };
        let screen = Border::new()
            .height(90.0)
            .corner_radius(4.0)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(1.0)
            .background(Brush::Solid(if on {
                Color::rgb(0x17, 0x2A, 0x45)
            } else {
                Color::rgb(0x05, 0x05, 0x05)
            }))
            .content(
                StackPanel::new()
                    .spacing(2.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .keyed_children(
                        screen_lines
                            .into_iter()
                            .enumerate()
                            .map(|(index, line)| KeyedView::new(index as u64 + u64::from(on) * 10, line)),
                    ),
            );

        // Name, model, then state, address and MAC on one line.
        let model = if device.model.is_empty() {
            "Samsung TV".to_string()
        } else {
            format!("Samsung {}", device.model)
        };
        let mut facts = vec![
            Border::new()
                .width(8.0)
                .height(8.0)
                .corner_radius(4.0)
                .background(Brush::Solid(color))
                .vertical_alignment(VerticalAlignment::Center)
                .into(),
            middle(status).font_size(13.0).into(),
        ];
        for part in [device.address.as_str(), device.mac.as_str()] {
            if !part.is_empty() {
                facts.push(middle_dim("·").font_size(13.0).into());
                facts.push(middle_dim(part).font_size(13.0).into());
            }
        }
        let identity = stack_spaced(
            2.0,
            vec![
                strong(device.name.clone()).font_size(20.0).max_lines(1).into(),
                middle_dim(model).into(),
                Border::new()
                    .margin(Thickness::new(0.0, 6.0, 0.0, 0.0))
                    .content(horizontal(8.0, facts))
                    .into(),
            ],
        );

        // TV settings as a square icon button, then power as the last action.
        let settings_button: View = Button::new()
            .automation_name("TV settings")
            .min_width(0.0)
            .width(FIELD_HEIGHT)
            .height(FIELD_HEIGHT)
            .on_click(ctx.message(Message::OpenDeviceDialog(Some(device.id.clone()))))
            .content(padded(0.0, small_icon(Icon::Settings)))
            .tooltip("TV settings")
            .into();
        let power = KeyedView::new(
            u64::from(on),
            command(
                ctx,
                Icon::Power,
                if on { "Turn off" } else { "Turn on" },
                accent_if(!on),
                !busy && known,
                Message::TestDevice(device.id.clone(), DeviceAction::TogglePower),
            ),
        );
        let actions = StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(8.0)
            .vertical_alignment(VerticalAlignment::Center)
            .keyed_children([KeyedView::new(100u64, settings_button), power]);

        let header = Grid::new()
            .columns([GridLength::Pixel(160.0), GridLength::STAR, GridLength::Auto])
            .column_spacing(20.0)
            .children((
                cell(0, screen),
                Border::new()
                    .grid_column(1)
                    .vertical_alignment(VerticalAlignment::Center)
                    .content(identity),
                cell(2, actions),
            ));

        let body: View = if !paired {
            split_row(
                stack_spaced(
                    2.0,
                    vec![
                        TextBlock::new().text("Not paired").into(),
                        dim(
                            "Turn on IP Remote on the TV (Settings > Connection > Network > \
                             Expert Settings), then pair and accept the prompt on the TV.",
                        ),
                    ],
                ),
                command(
                    ctx,
                    Icon::Add,
                    if busy { "Waiting for the TV…" } else { "Pair" },
                    Some(ButtonStyle::Accent),
                    !busy && !state.offline,
                    Message::TestDevice(device.id.clone(), DeviceAction::PairIpControl),
                ),
            )
        } else if on || standby {
            self.tv_controls(ctx, device, &state, busy, on)
        } else if state.offline {
            dim(if device.mac.is_empty() {
                "Not reachable. Add its MAC address to wake it with Wake-on-LAN."
            } else {
                "Not reachable. Turn on wakes it with Wake-on-LAN."
            })
        } else {
            View::empty()
        };
        let mut rows = vec![header, body];
        if let Some(text) = self.device_status.get(&device.id) {
            rows.push(middle_dim(text.clone()).into());
        }
        // The same space below the TV as between the control panels.
        card(stack_spaced(CARD_GAP, rows))
    }

    /// Controls of a paired TV, grouped by what they change: source and
    /// picture choices, the picture levels as vertical sliders side by side,
    /// then the enhancements. Every choice is a bar with all its values
    /// visible, drawn like the tabs in Settings. In standby they stay in place,
    /// unavailable.
    fn tv_controls(
        &self,
        ctx: &Ctx,
        device: &settings::Device,
        state: &ipcontrol::TvState,
        busy: bool,
        on: bool,
    ) -> View {
        const FADER: f64 = 150.0;
        let picture = self.picture.get(&device.id);
        let wide = self.content_width() >= 1000.0;
        // Levels get a little more room than the choices beside them.
        const LEVELS_SHARE: f64 = 1.2;
        let inner = self.content_width() - 40.0;
        let levels_width = if wide { (inner - CARD_GAP) * LEVELS_SHARE / (1.0 + LEVELS_SHARE) } else { inner };
        let fader_width = (levels_width - 34.0) / 6.0;
        let field = |name: &str, control: View| -> View {
            stack_spaced(6.0, vec![middle_dim(name).font_size(13.0).into(), control])
        };
        let panel = |title: &str, content: View| -> View {
            Border::new()
                .background(ThemeBrush::CardBackground)
                .border_brush(ThemeBrush::CardStroke)
                .border_thickness(1.0)
                .corner_radius(8.0)
                .padding(16.0)
                .content(stack_spaced(16.0, vec![strong(title).font_size(14.0).into(), content]))
                .into()
        };
        let choice = |setting: ipcontrol::PictureSetting| -> View {
            let current = picture
                .and_then(|picture| picture.get(setting.field))
                .and_then(|value| value.as_str());
            let options: Vec<(String, String)> = match setting.kind {
                ipcontrol::PictureKind::Choice([]) => ipcontrol::picture_modes(current.unwrap_or_default()),
                ipcontrol::PictureKind::Choice(values) => values
                    .iter()
                    .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
                    .collect(),
                ipcontrol::PictureKind::Level(..) => Vec::new(),
            };
            let selected = current.and_then(|current| options.iter().position(|(value, _)| value == current));
            let items = options
                .into_iter()
                .enumerate()
                .map(|(index, (_, label))| {
                    (label, Message::PictureChosen(device.id.clone(), setting.field, Some(index)))
                })
                .collect();
            field(
                setting.label,
                option_bar(ctx, setting.label, items, selected, on && current.is_some()),
            )
        };
        let fader = |name: &str, min: i64, max: i64, value: Option<i64>, changed: Callback<f64>| -> View {
            let enabled = on && value.is_some();
            stack_spaced(
                8.0,
                vec![
                    strong(value.filter(|_| on).map_or_else(|| "–".to_string(), |value| value.to_string()))
                        .font_size(14.0)
                        .horizontal_alignment(HorizontalAlignment::Center)
                        .into(),
                    Slider::new()
                        .orientation(Orientation::Vertical)
                        .height(FADER)
                        .horizontal_alignment(HorizontalAlignment::Center)
                        .minimum(min as f64)
                        .maximum(max as f64)
                        .step_frequency(1.0)
                        .value(value.unwrap_or(min) as f64)
                        .is_enabled(enabled)
                        .automation_name(name)
                        .on_value_changed(changed)
                        .into(),
                    fader_label(name, fader_width),
                ],
            )
        };

        // Source and picture.
        let input = field(
            "Input",
            option_bar(
                ctx,
                "Input",
                ipcontrol::INPUTS
                    .iter()
                    .enumerate()
                    .map(|(index, input)| (input_name(input), Message::InputChosen(device.id.clone(), Some(index))))
                    .collect(),
                state
                    .input
                    .as_deref()
                    .and_then(|input| ipcontrol::INPUTS.iter().position(|item| *item == input)),
                on && !busy,
            ),
        );
        let [tone, enhancements @ ..] = ipcontrol::PICTURE_OPTIONS;
        let source = panel(
            "Source and picture",
            stack_spaced(16.0, vec![input, choice(ipcontrol::PICTURE_MODE), choice(tone)]),
        );

        // Picture levels, Brightness (the backlight) first.
        let backlight = self
            .backlight_target
            .get(&device.id)
            .copied()
            .or(state.backlight)
            .map(i64::from);
        let id = device.id.clone();
        let mut faders = vec![fader(
            "Brightness",
            0,
            i64::from(ipcontrol::BACKLIGHT_MAX),
            backlight,
            ctx.callback(move |value| Message::BacklightChanged(id.clone(), value)),
        )];
        for setting in &ipcontrol::PICTURE_LEVELS {
            let ipcontrol::PictureKind::Level(min, max) = setting.kind else {
                continue;
            };
            let value = self
                .level_target
                .get(&(device.id.clone(), setting.field))
                .copied()
                .or_else(|| picture.and_then(|picture| picture.get(setting.field)).and_then(ipcontrol::level_value));
            let id = device.id.clone();
            let field = setting.field;
            faders.push(fader(
                setting.label,
                min,
                max,
                value,
                ctx.callback(move |value| Message::PictureLevelChanged(id.clone(), field, value)),
            ));
        }
        let mixer = Grid::new()
            .columns(vec![GridLength::STAR; faders.len()])
            .keyed_children(
                faders
                    .into_iter()
                    .enumerate()
                    .map(|(index, fader)| {
                        KeyedView::new(index as u64, Border::new().grid_column(index as i32).content(fader))
                    })
                    .collect::<Vec<_>>(),
            );
        let levels = panel("Picture levels", mixer.into());

        // Enhancements: four bars on one line, or two lines when narrow.
        let extras: Vec<View> = enhancements.into_iter().map(choice).collect();
        let row = |items: Vec<View>| -> View {
            let count = items.len();
            Grid::new()
                .columns(vec![GridLength::STAR; count])
                .column_spacing(16.0)
                .keyed_children(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(index, item)| {
                            KeyedView::new(index as u64, Border::new().grid_column(index as i32).content(item))
                        })
                        .collect::<Vec<_>>(),
                )
                .into()
        };
        let enhancements = panel(
            "Enhancements",
            if wide {
                row(extras)
            } else {
                let mut extras = extras;
                let second = extras.split_off(2);
                stack_spaced(16.0, vec![row(extras), row(second)])
            },
        );

        let top = if wide {
            Grid::new()
                .columns([GridLength::STAR, GridLength::Star(LEVELS_SHARE)])
                .column_spacing(CARD_GAP)
                .children((
                    Border::new().grid_column(0).content(source),
                    Border::new().grid_column(1).content(levels),
                ))
                .into()
        } else {
            stack_spaced(CARD_GAP, vec![source, levels])
        };
        let mut parts = vec![top, enhancements];
        if !on {
            parts.push(horizontal(
                8.0,
                vec![
                    sized_icon(Icon::Info, 14.0),
                    middle_dim("Picture settings can be changed while the TV is on.")
                        .font_size(13.0)
                        .into(),
                ],
            ));
        }
        stack_spaced(CARD_GAP, parts)
    }
    /// Add or change a TV: found on the network, or by its address.
    fn device_dialog(&self, ctx: &Ctx) -> View {
        let editing = self.editing_device.is_some();
        let square = |icon: Icon, label: &str, enabled: bool, msg: Message| -> View {
            Border::new().grid_column(1).content(
                Button::new()
                    .automation_name(label)
                    .min_width(0.0)
                    .width(FIELD_HEIGHT)
                    .height(FIELD_HEIGHT)
                    .is_enabled(enabled)
                    .on_click(ctx.message(msg))
                    .content(padded(0.0, small_icon(icon))),
            )
        };
        let mut content = Vec::new();
        if !editing {
            let selected = self
                .found_tvs
                .iter()
                .position(|tv| tv.address == self.device_address_input.trim());
            let picker = Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(12.0)
                .children((
                    ComboBox::new()
                        .grid_column(0)
                        .automation_name("TVs on your network")
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .height(FIELD_HEIGHT)
                        .placeholder_text(if self.scanning {
                            "Searching your network…"
                        } else if self.found_tvs.is_empty() {
                            "No new TVs found; enter the address below"
                        } else {
                            "Choose a TV"
                        })
                        .items_source(
                            self.found_tvs
                                .iter()
                                .map(samsung::FoundTv::label)
                                .collect::<Vec<_>>(),
                        )
                        .selected_index(selected)
                        .on_selection_changed(ctx.callback(Message::FoundTvChosen)),
                    square(Icon::Refresh, "Search again", !self.scanning, Message::ScanForTvs),
                ));
            content.push(named("On your network", picker));
        }
        let address_valid = self
            .device_address_input
            .trim()
            .parse::<std::net::Ipv4Addr>()
            .is_ok();
        let address = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(12.0)
            .children((
                Border::new().grid_column(0).content(text_field(
                    "TV IP address",
                    "192.168.1.100",
                    &self.device_address_input,
                    ctx.callback(Message::DeviceAddressChanged),
                )),
                square(
                    Icon::Search,
                    "Find the TV at this address",
                    address_valid && !self.detecting,
                    Message::DetectTv,
                ),
            ));
        content.push(named("IP address", address));
        content.push(named(
            "Name",
            text_field(
                "TV name",
                "Living room TV",
                &self.device_name_input,
                ctx.callback(Message::DeviceNameChanged),
            ),
        ));
        content.push(named(
            "MAC address",
            text_field(
                "TV MAC address",
                "Filled in when the TV is found",
                &self.device_mac_input,
                ctx.callback(Message::DeviceMacChanged),
            ),
        ));
        let typed = !self.device_address_input.trim().is_empty();
        let problem = if !self.device_validation_message.is_empty() {
            Some(self.device_validation_message.clone())
        } else if self.detecting {
            None
        } else if typed && !address_valid {
            Some("Enter a valid IPv4 address".to_string())
        } else if !self.device_mac_input.trim().is_empty()
            && crate::wol::parse_mac(self.device_mac_input.trim()).is_err()
        {
            Some("Enter the MAC address as AA:BB:CC:DD:EE:FF".to_string())
        } else {
            None
        };
        if let Some(problem) = problem {
            content.push(
                TextBlock::new()
                    .text(problem)
                    .foreground(Brush::Theme(ThemeBrush::SystemCritical))
                    .text_wrapping(TextWrapping::Wrap)
                    .into(),
            );
        } else if self.detecting {
            content.push(dim("Looking for the TV…"));
        } else if !self.device_model_input.is_empty() {
            content.push(dim(format!("Found {}", self.device_model_input)));
        }
        if let Some(id) = &self.editing_device {
            content.push(
                Border::new()
                    .margin(Thickness::new(0.0, 4.0, 0.0, 0.0))
                    .horizontal_alignment(HorizontalAlignment::Left)
                    .content(command(
                        ctx,
                        Icon::Delete,
                        "Remove this TV",
                        None,
                        true,
                        Message::AskRemoveDevice(id.clone()),
                    ))
                    .into(),
            );
        }
        dialog(Dialog {
            open: self.device_dialog_open,
            title: if editing { "Edit TV" } else { "Add TV" },
            width: 460.0,
            content: stack_spaced(12.0, content),
            primary: Some((
                if editing { Icon::Save } else { Icon::Add },
                if editing { "Save" } else { "Add" },
                self.validate_device_form().is_ok(),
            )),
            close: "Cancel",
            closed: ctx.callback(Message::DeviceDialogClosed),
        })
    }

    fn remove_device_dialog(&self, ctx: &Ctx) -> View {
        let name = self
            .remove_device
            .as_deref()
            .and_then(|id| self.device_by_id(id))
            .map_or_else(|| "this TV".to_string(), |device| device.name.clone());
        dialog(Dialog {
            open: self.remove_device.is_some(),
            title: "Remove TV?",
            width: 400.0,
            content: label(format!(
                "{name} and its pairing are removed from this PC. You can add it again later."
            )),
            primary: Some((Icon::Delete, "Remove", true)),
            close: "Cancel",
            closed: ctx.callback(Message::RemoveDialogClosed),
        })
    }

    /// Asks before an exception, a preset or toggle, or the log is deleted.
    fn remove_item_dialog(&self, ctx: &Ctx) -> View {
        let (title, text) = match self.remove_item {
            Some(Removal::Exception(index)) => {
                let name = self
                    .settings
                    .protection
                    .exceptions
                    .get(index)
                    .map_or_else(|| "this app".to_string(), |exception| exception.friendly_name.clone());
                ("Remove exception?", format!("{name} is removed from the exceptions. You can add it again later."))
            }
            Some(Removal::Preset(index)) => {
                let preset = self.settings.presets.get(index);
                let toggle = preset.is_some_and(|preset| preset.kind == settings::TOGGLE);
                let name = preset.map_or_else(|| "It".to_string(), |preset| preset.name.clone());
                (
                    if toggle { "Remove toggle?" } else { "Remove preset?" },
                    format!("{name} and its shortcut are removed. This cannot be undone."),
                )
            }
            Some(Removal::Log) | None => ("Clear the log?", "Every line of this session's log is removed.".to_string()),
        };
        dialog(Dialog {
            open: self.remove_item.is_some(),
            title,
            width: 400.0,
            content: label(text),
            primary: Some((Icon::Delete, if self.remove_item == Some(Removal::Log) { "Clear" } else { "Remove" }, true)),
            close: "Cancel",
            closed: ctx.callback(Message::RemoveItemClosed),
        })
    }

    // ----------------------------------------------------------- Presets

    /// The toggles or the presets, as cards, with a card to add one.
    fn shortcut_list(&self, ctx: &Ctx, kind: &str) -> View {
        if self.settings.devices.is_empty() {
            return card(dim("Add a TV on the Devices page first."));
        }
        let mut cards: Vec<View> = self
            .settings
            .presets
            .iter()
            .enumerate()
            .filter(|(_, preset)| preset.kind == kind)
            .map(|(index, preset)| self.preset_card(ctx, index, preset))
            .collect();
        let add = if kind == settings::TOGGLE { "Add toggle" } else { "Add preset" };
        cards.push(add_card(ctx, add, Message::OpenPresetDialog(None)));
        if self.content_width() >= 700.0 { pairs(cards) } else { stack(cards) }
    }

    /// One preset or toggle: its name, its TV and buttons, what a preset
    /// changes, then its shortcut and a button that runs it.
    fn preset_card(&self, ctx: &Ctx, index: usize, preset: &settings::Preset) -> View {
        let toggle = preset.kind == settings::TOGGLE;
        let device = self.device_by_id(&preset.device);
        let name = &preset.name;
        let header = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(12.0)
            .children((
                // The TV right after the name.
                cell(
                    0,
                    horizontal(
                        12.0,
                        vec![
                            strong(name.clone()).font_size(15.0).max_lines(1).into(),
                            middle_dim(format!(
                                "({})",
                                device.map_or_else(|| "No TV".to_string(), |device| device.name.clone())
                            ))
                            .max_lines(1)
                                .into(),
                        ],
                    ),
                ),
                cell(
                    1,
                    horizontal(
                        2.0,
                        vec![
                            icon_button(ctx, Icon::Tune, format!("Edit {name}"), Message::OpenPresetDialog(Some(index))),
                            icon_button(ctx, Icon::Delete, format!("Remove {name}"), Message::AskRemove(Removal::Preset(index))),
                            Border::new()
                                .margin(Thickness::new(8.0, 0.0, 0.0, 0.0))
                                .content(switch(
                                    &format!("Shortcut of {name}"),
                                    preset.enabled,
                                    ctx.callback(move |value| Message::PresetEnabled(index, value)),
                                ))
                                .into(),
                        ],
                    ),
                ),
            ));

        let changes: Vec<String> = presets::preset_keys()
            .into_iter()
            .filter_map(|key| preset.values.get(key).map(|value| presets::describe(key, value)))
            .collect();

        let refused = self.hotkeys_refused.contains(&preset.id);
        let shortcut: View = match &preset.hotkey {
            Some(hotkey) => {
                let mut parts = vec![key_caps(hotkeys::describe(hotkey))];
                if !preset.enabled {
                    parts.push(middle_dim("Shortcut off").into());
                } else if refused {
                    parts.push(middle_dim("Used by another program").into());
                }
                horizontal(12.0, parts)
            }
            None => middle_dim("No shortcut").into(),
        };
        let busy = self.preset_busy.contains(&preset.id);
        let run = command(
            ctx,
            if toggle { Icon::Refresh } else { Icon::Play },
            if busy {
                "Working…"
            } else if toggle {
                "Toggle"
            } else {
                "Apply"
            },
            None,
            !busy && device.is_some(),
            Message::RunPreset(preset.id.clone()),
        );
        let mut rows = vec![header];
        if !toggle {
            rows.push(dim(if changes.is_empty() { "Changes nothing".to_string() } else { changes.join("  ·  ") }));
        }
        rows.push(split_row(shortcut, run));
        card(stack_spaced(12.0, rows))
    }

    /// Add or change a preset or a toggle.
    fn preset_dialog(&self, ctx: &Ctx) -> View {
        let form = &self.preset_form;
        let toggle = form.kind == settings::TOGGLE;
        let editing = matches!(self.preset_dialog, Some(Some(_)));
        let title = match (editing, toggle) {
            (false, false) => "Add preset",
            (true, false) => "Edit preset",
            (false, true) => "Add toggle",
            (true, true) => "Edit toggle",
        };
        let two = |left: View, right: View| -> View {
            Grid::new()
                .columns([GridLength::STAR, GridLength::STAR])
                .column_spacing(12.0)
                .children((
                    Border::new().grid_column(0).vertical_alignment(VerticalAlignment::Bottom).content(left),
                    Border::new().grid_column(1).vertical_alignment(VerticalAlignment::Bottom).content(right),
                ))
                .into()
        };
        // The keys, or what to do; Record listens for new ones.
        let keys: View = if self.recording {
            middle("Press the keys…  Esc cancels").font_size(13.0).into()
        } else {
            match &form.hotkey {
                Some(hotkey) => key_caps(hotkeys::describe(hotkey)),
                None => middle_dim("None").into(),
            }
        };
        let mut shortcut_parts: Vec<View> = vec![
            Border::new()
                .grid_column(0)
                .height(FIELD_HEIGHT)
                .padding(Thickness::xy(8.0, 0.0))
                .corner_radius(4.0)
                .background(ThemeBrush::ControlFill)
                .border_brush(if self.recording { ThemeBrush::Accent } else { ThemeBrush::ControlStroke })
                .border_thickness(1.0)
                .content(Border::new().vertical_alignment(VerticalAlignment::Center).content(keys))
                .into(),
            Border::new()
                .grid_column(1)
                .content(
                    Button::new()
                        .automation_name("Record a shortcut")
                        .is_enabled(!self.recording)
                        .height(FIELD_HEIGHT)
                        .on_click(ctx.message(Message::RecordShortcut))
                        .content(middle("Record")),
                )
                .into(),
        ];
        if form.hotkey.is_some() && !self.recording {
            shortcut_parts.push(
                Border::new()
                    .grid_column(2)
                    .content(
                        Button::new()
                            .automation_name("Remove the shortcut")
                            .min_width(0.0)
                            .width(FIELD_HEIGHT)
                            .height(FIELD_HEIGHT)
                            .on_click(ctx.message(Message::ClearShortcut))
                            .content(padded(0.0, small_icon(Icon::Cancel))),
                    )
                    .into(),
            );
        }
        let shortcut = named(
            "Shortcut",
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto, GridLength::Auto])
                .column_spacing(6.0)
                .keyed_children(
                    shortcut_parts
                        .into_iter()
                        .enumerate()
                        .map(|(index, part)| KeyedView::new(index as u64, part))
                        .collect::<Vec<_>>(),
                ),
        );
        let name = named(
            "Name",
            text_field("Name", if toggle { "Game mode" } else { "Night" }, &form.name, ctx.callback(Message::PresetNameChanged)),
        );
        let tv = named(
            "TV",
            ComboBox::new()
                .automation_name("TV")
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .items_source(self.settings.devices.iter().map(|device| device.name.clone()).collect::<Vec<_>>())
                .selected_index(self.settings.devices.iter().position(|device| device.id == form.device))
                .on_selection_changed(ctx.callback(Message::PresetDeviceChosen)),
        );

        let mut content = vec![two(name, tv), shortcut];
        if toggle {
            let setting = named(
                "Setting",
                ComboBox::new()
                    .automation_name("Setting")
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .items_source(presets::TOGGLES.iter().map(|(_, label)| *label).collect::<Vec<_>>())
                    .selected_index(presets::TOGGLES.iter().position(|(key, _)| *key == form.toggle))
                    .on_selection_changed(ctx.callback(Message::PresetToggleChosen)),
            );
            content.push(setting);
            content.push(dim(match form.toggle.as_str() {
                presets::PANEL => {
                    "Each press turns the panel off if it is on, and back on if it is off. Unlike \
                     protection, the mouse and keyboard do not turn it back on."
                }
                "gameMode" => "Each press turns it on if it is off, and off if it is on. Auto counts as on.",
                _ => "Each press turns it on if it is off, and off if it is on.",
            }));
        } else {
            let start = command(ctx, Icon::Refresh, "Current TV values", None, true, Message::PresetReadTv);
            content.push(split_row(
                stack_spaced(
                    2.0,
                    vec![
                        middle("Settings to change").into(),
                        middle_dim("Only ticked settings change.").font_size(12.0).into(),
                    ],
                ),
                start,
            ));
            // The list scrolls inside the dialog, so Save stays in view.
            content.push(
                ScrollViewer::new()
                    .height((self.window_height - 560.0).clamp(160.0, 640.0))
                    .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
                    .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
                    .content(self.preset_settings(ctx))
                    .into(),
            );
        }
        if let Some(problem) = self.preset_problem() {
            content.push(dim(problem));
        }
        dialog(Dialog {
            open: self.preset_dialog.is_some(),
            title,
            width: 500.0,
            content: stack_spaced(12.0, content),
            primary: Some((Icon::Save, "Save", self.preset_problem().is_none())),
            close: "Cancel",
            closed: ctx.callback(Message::PresetDialogClosed),
        })
    }

    /// Every setting a preset can change, each with a tick box: only ticked
    /// ones are changed. Changing a value ticks it.
    fn preset_settings(&self, ctx: &Ctx) -> View {
        let value = |key: &str| self.preset_values.get(key).cloned().unwrap_or_default();
        let choice_bar = |key: &'static str, options: Vec<(String, String)>| -> View {
            let current = value(key);
            let current = current.as_str().unwrap_or_default();
            let selected = options.iter().position(|(known, _)| known == current);
            option_bar(
                ctx,
                presets::label(key),
                options
                    .into_iter()
                    .map(|(known, label)| (label, Message::PresetValueChosen(key, serde_json::json!(known))))
                    .collect(),
                selected,
                true,
            )
        };
        let level = |key: &'static str, min: i64, max: i64| -> View {
            let current = ipcontrol::level_value(&value(key)).unwrap_or(min);
            Grid::new()
                .columns([GridLength::STAR, GridLength::Pixel(30.0)])
                .column_spacing(8.0)
                .children((
                    cell(
                        0,
                        Slider::new()
                            .minimum(min as f64)
                            .maximum(max as f64)
                            .step_frequency(1.0)
                            .value(current as f64)
                            .automation_name(presets::label(key))
                            .on_value_changed(ctx.callback(move |value| Message::PresetLevelChanged(key, value))),
                    ),
                    cell(1, strong(current.to_string()).horizontal_alignment(HorizontalAlignment::Right)),
                ))
                .into()
        };
        let control = |key: &'static str| -> View {
            match key {
                presets::POWER => choice_bar(
                    key,
                    presets::POWER_VALUES.iter().map(|(known, label)| ((*known).into(), (*label).into())).collect(),
                ),
                presets::INPUT => choice_bar(
                    key,
                    ipcontrol::INPUTS.iter().map(|input| ((*input).into(), presets::input_name(input))).collect(),
                ),
                presets::BACKLIGHT => level(key, 0, i64::from(ipcontrol::BACKLIGHT_MAX)),
                _ => match ipcontrol::picture_setting(key).map(|setting| setting.kind) {
                    Some(ipcontrol::PictureKind::Choice([])) => {
                        choice_bar(key, ipcontrol::picture_modes(value(key).as_str().unwrap_or_default()))
                    }
                    Some(ipcontrol::PictureKind::Choice(values)) => choice_bar(
                        key,
                        values.iter().map(|(known, label)| ((*known).into(), (*label).into())).collect(),
                    ),
                    Some(ipcontrol::PictureKind::Level(min, max)) => level(key, min, max),
                    None => View::empty(),
                },
            }
        };
        let row = |key: &'static str| -> View {
            let ticked = self.preset_ticked.contains(key);
            let label = presets::label(key);
            Grid::new()
                .columns([GridLength::Pixel(28.0), GridLength::Pixel(100.0), GridLength::STAR])
                .column_spacing(4.0)
                .min_height(BAR_HEIGHT)
                .children((
                    cell(
                        0,
                        CheckBox::new()
                            .automation_name(format!("Change {label}"))
                            .min_width(0.0)
                            .is_checked(ticked)
                            .on_is_checked_changed(ctx.callback(move |value| Message::PresetTicked(key, value))),
                    ),
                    cell(1, if ticked { middle(label) } else { middle_dim(label) }),
                    cell(2, control(key)),
                ))
                .into()
        };
        let keys = presets::preset_keys();
        let group = |title: &str, keys: &[&'static str]| -> View {
            stack_spaced(
                4.0,
                std::iter::once(middle_dim(title).font_weight(FontWeight::SEMI_BOLD).into())
                    .chain(keys.iter().map(|key| row(key)))
                    .collect(),
            )
        };
        let picture_count = 3 + ipcontrol::PICTURE_LEVELS.len();
        Border::new()
            .padding(12.0)
            .corner_radius(6.0)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(1.0)
            .background(ThemeBrush::CardBackground)
            .content(stack_spaced(
                12.0,
                vec![
                    group("Power and source", &keys[..2]),
                    group("Picture", &keys[2..2 + picture_count]),
                    group("Enhancements", &keys[2 + picture_count..]),
                ],
            ))
            .into()
    }
    // -------------------------------------------------------- Protection

    /// Title and explanation of what protection is doing now.
    fn protection_summary(&self) -> (String, Vec<String>) {
        let state = &self.protection_state;
        let chosen: Vec<&idle::ScreenState> =
            state.screens.iter().filter(|screen| screen.chosen).collect();
        let names = |screens: &[&idle::ScreenState]| {
            screens
                .iter()
                .map(|state| state.screen.name.clone())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let paused: Vec<String> = chosen
            .iter()
            .filter_map(|screen| {
                screen
                    .paused
                    .as_ref()
                    .map(|reason| format!("{} stays on: {reason}.", screen.screen.name))
            })
            .collect();
        if self.previewing {
            return (
                "Previewing".into(),
                vec!["Move the mouse or press a key to end it.".into()],
            );
        }
        if self.protecting {
            let covered: Vec<&idle::ScreenState> =
                chosen.iter().copied().filter(|screen| screen.cover).collect();
            let mut lines = vec!["Any mouse movement or key press ends it.".to_string()];
            lines.extend(paused);
            return (format!("Protecting {}", names(&covered)), lines);
        }
        if !self.settings.protection.enabled {
            return (
                "Protection is off".into(),
                vec!["Turn it on to cover the chosen screens when the PC is idle.".into()],
            );
        }
        if chosen.is_empty() {
            return (
                "No screen chosen".into(),
                vec!["Choose at least one screen to protect.".into()],
            );
        }
        let remaining = state.timeout.saturating_sub(state.idle_for).as_secs();
        let mut lines = vec![format!(
            "{} turns black after {} without input; {}:{:02} left now.",
            names(&chosen),
            duration_text(self.settings.protection.idle_seconds()),
            remaining / 60,
            remaining % 60
        )];
        let all_paused = chosen.iter().all(|screen| screen.paused.is_some());
        lines.extend(paused);
        (
            if all_paused { "Paused" } else { "Watching" }.into(),
            lines,
        )
    }

    fn protection_page(&self, ctx: &Ctx) -> View {
        let (title, lines) = self.protection_summary();
        let status = card(split_row(
            horizontal(
                14.0,
                vec![
                    sized_icon(Icon::Shield, 28.0),
                    stack_spaced(
                        2.0,
                        std::iter::once(strong(title).font_size(16.0).into())
                            .chain(lines.into_iter().map(dim))
                            .collect(),
                    ),
                ],
            ),
            if self.previewing {
                button(ctx, Icon::Pause, "Stop preview", Message::PreviewProtection(false))
            } else {
                button(ctx, Icon::Play, "Preview", Message::PreviewProtection(true))
            },
        ));

        // Screens open in their own dialog, from a button like the ones on
        // the exceptions, next to the switch.
        let screens_button: View = Button::new()
            .style(ButtonStyle::Subtle)
            .automation_name("Screens")
            .min_width(0.0)
            .width(32.0)
            .height(32.0)
            .vertical_alignment(VerticalAlignment::Center)
            .on_click(ctx.message(Message::OpenScreensDialog))
            .content(padded(0.0, small_icon(Icon::Tune)))
            .tooltip("Screens")
            .into();
        let protection = stack(vec![
            group_title("Settings"),
            setting(
                "Protect when the PC is idle",
                if self.service_state == crate::service::State::Running {
                    "Also covers the lock and sign-in screens."
                } else {
                    "The lock and sign-in screens are covered only while the Windows service is on (Automations page)."
                },
                horizontal(
                    12.0,
                    vec![
                        screens_button,
                        switch(
                            "Protect when the PC is idle",
                            self.settings.protection.enabled,
                            ctx.callback(Message::ProtectionEnabledChanged),
                        ),
                    ],
                ),
            ),
            setting(
                "Idle time, in seconds",
                "",
                stepper(
                    ctx,
                    "idle time in seconds",
                    &self.idle_seconds_input,
                    ctx.callback(Message::IdleSecondsChanged),
                    Message::StepIdleSeconds(-5),
                    Message::StepIdleSeconds(5),
                ),
            ),
            setting(
                "Protection type",
                "",
                choice(
                    ctx,
                    "Protection type",
                    &[
                        (settings::DARKEN_OVERLAY, "Black overlay"),
                        (settings::DARKEN_PICTURE_OFF, "TV picture off"),
                    ],
                    &self.settings.protection.darken,
                    true,
                    Message::ProtectionDarkenChanged,
                ),
            ),
        ]);
        let keep_on = stack(vec![
            group_title("Keep a screen on while"),
            setting(
                "An app is fullscreen",
                "",
                switch(
                    "Keep a screen on while an app is fullscreen",
                    self.settings.protection.ignore_fullscreen,
                    ctx.callback(Message::IgnoreFullscreenChanged),
                ),
            ),
            setting(
                "A video is playing",
                "",
                switch(
                    "Keep a screen on while a video is playing",
                    self.settings.protection.ignore_video_wake_lock,
                    ctx.callback(Message::IgnoreVideoWakeLockChanged),
                ),
            ),
            setting(
                "A screensaver is running",
                "",
                switch(
                    "Keep the screens on while a screensaver is running",
                    self.settings.protection.ignore_manual_screensaver,
                    ctx.callback(Message::IgnoreManualScreensaverChanged),
                ),
            ),
        ]);

        // Exceptions under both columns, as one grid of two columns.
        let mut items: Vec<View> = self
            .settings
            .protection
            .exceptions
            .iter()
            .enumerate()
            .map(|(index, exception)| self.exception_card(ctx, index, exception))
            .collect();
        items.push(add_card(ctx, "Add exception", Message::OpenExceptionDialog(None)));
        let wide = self.content_width() >= 700.0;
        let exceptions = stack(vec![
            group_title("Exceptions"),
            if wide { pairs(items) } else { stack(items) },
        ]);

        let top = if wide {
            Grid::new()
                .columns([GridLength::STAR, GridLength::STAR])
                .column_spacing(CARD_GAP)
                .children((
                    Border::new()
                        .grid_column(0)
                        .vertical_alignment(VerticalAlignment::Top)
                        .content(protection),
                    Border::new()
                        .grid_column(1)
                        .vertical_alignment(VerticalAlignment::Top)
                        .content(keep_on),
                ))
                .into()
        } else {
            stack(vec![protection, keep_on])
        };
        stack(vec![page_header("Protection", &self.status), status, top, exceptions])
    }

    /// The screens, each with a switch to protect it and what it does now.
    fn screens_dialog(&self, ctx: &Ctx) -> View {
        let state = &self.protection_state;
        let mut rows: Vec<View> = Vec::new();
        for screen in &state.screens {
            let id = screen.screen.id.clone();
            let now = if !screen.chosen {
                "Not protected".to_string()
            } else if self.protecting && screen.cover {
                "Dark now".to_string()
            } else if let Some(reason) = &screen.paused {
                format!("Stays on: {reason}")
            } else {
                "Watching".to_string()
            };
            let detail = format!(
                "{} × {}{}  ·  {now}",
                screen.screen.width(),
                screen.screen.height(),
                if screen.screen.primary { ", main screen" } else { "" }
            );
            rows.push(setting_row(
                stack_spaced(
                    2.0,
                    vec![TextBlock::new().text(screen.screen.name.clone()).into(), dim(detail)],
                ),
                switch(
                    &format!("Protect {}", screen.screen.name),
                    screen.chosen,
                    ctx.callback(move |value| Message::ProtectScreen(id.clone(), value)),
                ),
            ));
        }
        if let Some(error) = &state.video_error {
            rows.push(dim(format!("{error}; videos cannot keep a screen on.")));
        }
        dialog(Dialog {
            open: self.screens_dialog_open,
            title: "Screens",
            width: 460.0,
            content: stack(rows),
            primary: None,
            close: "Close",
            closed: ctx.callback(|_: ContentDialogResult| Message::ScreensDialogClosed),
        })
    }

    /// One exception: its app, an on/off switch, and its conditions as quick
    /// toggles.
    fn exception_card(
        &self,
        ctx: &Ctx,
        index: usize,
        exception: &settings::ProcessException,
    ) -> View {
        let icon_button = |icon: Icon, label: String, msg: Message| -> View {
            Button::new()
                .style(ButtonStyle::Subtle)
                .automation_name(label.clone())
                .min_width(0.0)
                .width(32.0)
                .height(32.0)
                .on_click(ctx.message(msg))
                .content(padded(0.0, small_icon(icon)))
                .tooltip(label)
        };
        let name = &exception.friendly_name;
        let file = if exception.path.is_empty() {
            exception.binary.clone()
        } else {
            exception.path.clone()
        };
        let picture = match self.app_icons.get(&crate::ui::icon_key(exception)) {
            Some(Some(bytes)) => Image::new()
                .source_data(EncodedImage::new(bytes.clone()))
                .width(28.0)
                .height(28.0)
                .vertical_alignment(VerticalAlignment::Center)
                .into(),
            _ => sized_icon(Icon::File, 28.0),
        };
        let header = Grid::new()
            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
            .column_spacing(12.0)
            .children((
                cell(0, picture),
                cell(1, strong(name.clone()).max_lines(1).tooltip(file)),
                cell(
                    2,
                    horizontal(
                        2.0,
                        vec![
                            icon_button(
                                Icon::Tune,
                                format!("Edit {name}"),
                                Message::OpenExceptionDialog(Some(index)),
                            ),
                            icon_button(
                                Icon::Delete,
                                format!("Remove {name}"),
                                Message::AskRemove(Removal::Exception(index)),
                            ),
                            Border::new()
                                .margin(Thickness::new(8.0, 0.0, 0.0, 0.0))
                                .content(switch(
                                    &format!("Apply the {name} exception"),
                                    exception.enabled,
                                    ctx.callback(move |value| Message::ExceptionEnabled(index, value)),
                                )),
                        ],
                    ),
                ),
            ));
        let chips = Condition::ALL.iter().enumerate().map(|(column, condition)| {
            let condition = *condition;
            let on = condition.get(exception);
            KeyedView::new(
                column as u64,
                Border::new().grid_column(column as i32).content(
                    Button::new()
                        .style(accent_if(on))
                        .automation_name(format!(
                            "Only when {}{}",
                            condition.label(),
                            if on { ", on" } else { "" }
                        ))
                        .is_enabled(exception.enabled)
                        .min_width(0.0)
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .on_click(ctx.message(Message::ExceptionCondition(index, condition, !on)))
                        .content(
                            Border::new()
                                .horizontal_alignment(HorizontalAlignment::Center)
                                .content(horizontal(
                                    6.0,
                                    vec![
                                        small_icon(condition.icon()),
                                        middle(condition.label()).into(),
                                    ],
                                )),
                        )
                        .tooltip(condition.description()),
                ),
            )
        });
        let chips = Grid::new()
            .columns(vec![GridLength::STAR; Condition::ALL.len()])
            .column_spacing(12.0)
            .keyed_children(chips.collect::<Vec<_>>());
        card(stack_spaced(12.0, vec![header, chips]))
    }

    fn exception_dialog(&self, ctx: &Ctx) -> View {
        let form = &self.exception_form;
        let selected = self
            .running_apps
            .iter()
            .position(|(name, _)| name.eq_ignore_ascii_case(&form.binary));
        let picker = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(8.0)
            .children((
                ComboBox::new()
                    .grid_column(0)
                    .automation_name("Open app")
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .height(FIELD_HEIGHT)
                    .placeholder_text(if self.running_apps.is_empty() {
                        "Looking for open apps…"
                    } else {
                        "Choose an open app"
                    })
                    .items_source(
                        self.running_apps
                            .iter()
                            .map(|(name, _)| name.clone())
                            .collect::<Vec<_>>(),
                    )
                    .selected_index(selected)
                    .on_selection_changed(ctx.callback(Message::RunningAppChosen)),
                Border::new().grid_column(1).content(
                    Button::new()
                        // No tooltips inside the dialog: they crash XAML at startup.
                        .automation_name("Browse for an app")
                        .min_width(0.0)
                        .width(FIELD_HEIGHT)
                        .height(FIELD_HEIGHT)
                        .on_click(ctx.message(Message::BrowseExceptionExe))
                        .content(padded(0.0, small_icon(Icon::Folder))),
                ),
            ));
        let conditions = Condition::ALL
            .iter()
            .map(|condition| {
                let condition = *condition;
                CheckBox::new()
                    .automation_name(condition.label())
                    .is_checked(condition.get(form))
                    .on_is_checked_changed(
                        ctx.callback(move |value| Message::ExceptionConditionChanged(condition, value)),
                    )
                    .content(horizontal(
                        8.0,
                        vec![
                            small_icon(condition.icon()),
                            middle(condition.label()).into(),
                        ],
                    ))
            })
            .collect::<Vec<View>>();
        let content = vec![
            named("Application", picker),
            named(
                "Executable",
                text_field(
                    "Executable name",
                    "vlc.exe  (* and ? match any text)",
                    &form.binary,
                    ctx.callback(Message::ExceptionBinaryChanged),
                ),
            ),
            named(
                "Name",
                text_field(
                    "Exception name",
                    "Shown in the list",
                    &form.friendly_name,
                    ctx.callback(Message::ExceptionNameChanged),
                ),
            ),
            named(
                "Only when the app is (none: whenever it runs)",
                Grid::new()
                    .columns([GridLength::STAR, GridLength::STAR, GridLength::STAR])
                    .column_spacing(12.0)
                    .keyed_children(
                        conditions
                            .into_iter()
                            .enumerate()
                            .map(|(index, view)| KeyedView::new(index as u64, cell(index as i32, view)))
                            .collect::<Vec<_>>(),
                    ),
            ),
        ];
        let editing = matches!(self.exception_dialog, Some(Some(_)));
        dialog(Dialog {
            open: self.exception_dialog.is_some(),
            title: if editing {
                "Edit exception"
            } else {
                "Add exception"
            },
            width: 460.0,
            content: stack_spaced(12.0, content),
            primary: Some((
                if editing { Icon::Save } else { Icon::Add },
                if editing { "Save" } else { "Add" },
                !form.binary.trim().is_empty(),
            )),
            close: "Cancel",
            closed: ctx.callback(Message::ExceptionDialogClosed),
        })
    }
    // -------------------------------------------------------- Automation

    fn automation_page(&self, ctx: &Ctx) -> View {
        let tabs = AUTOMATION_TABS.map(|(id, icon, text)| Tab {
            id,
            label: id.into(),
            name: id.into(),
            icon,
            text,
        });
        let tabs = tab_bar(
            ctx,
            &tabs,
            self.automation_tab,
            self.content_width(),
            Message::AutomationTabSelected,
            self.is_dark,
            true,
        );
        let body = match self.automation_tab {
            "Toggles" => self.shortcut_list(ctx, settings::TOGGLE),
            "Presets" => self.shortcut_list(ctx, settings::PRESET),
            _ => self.windows_events(ctx),
        };
        stack(vec![
            page_header("Automations", &self.status),
            tabs,
            KeyedTab::wrap(self.automation_tab, body),
        ])
    }

    /// TVs turned on and off by Windows events, and the service.
    fn windows_events(&self, ctx: &Ctx) -> View {
        let event_toggle = |key: &'static str, label: &str, enabled: bool, off: bool| {
            setting(
                label,
                "",
                switch(
                    label,
                    enabled,
                    ctx.callback(move |value| {
                        if off {
                            Message::ToggleTurnOff(key, value)
                        } else {
                            Message::ToggleTurnOn(key, value)
                        }
                    }),
                ),
            )
        };
        // Same order on both sides: each event faces its opposite.
        let turn_on = settings::AUTOMATION_EVENTS.iter().map(|((key, label), _)| {
            event_toggle(key, label, self.settings.automation.turn_on.contains(*key), false)
        });
        let turn_off = settings::AUTOMATION_EVENTS.iter().map(|(_, (key, label))| {
            event_toggle(key, label, self.settings.automation.turn_off.contains(*key), true)
        });
        let half = (self.content_width() - 16.0) / 2.0;
        let one_column = half < 290.0;
        let on = stack(std::iter::once(section("Turn ON")).chain(turn_on).collect());
        let off = stack(std::iter::once(section("Turn OFF")).chain(turn_off).collect());
        let service_text = match self.service_state {
            _ if self.service_busy => "Working…",
            crate::service::State::Running => {
                "Running. Handles every event below except idle and active, also while the \
                 app is closed, and is asked first when Windows shuts down or restarts, even \
                 when it is forced."
            }
            crate::service::State::Stopped => "Installed but stopped. Turn it off and on again to restart it.",
            crate::service::State::Starting => "Starting…",
            crate::service::State::Stopping => "Stopping…",
            crate::service::State::NotInstalled => {
                "Not installed. Automations run only while the app is open."
            }
            crate::service::State::Unknown => "Its state cannot be read.",
        };
        let service_on = !matches!(
            self.service_state,
            crate::service::State::NotInstalled | crate::service::State::Unknown
        );
        let service = setting(
            "Windows service",
            service_text,
            switch(
                "Windows service",
                service_on,
                ctx.callback(Message::ToggleService),
            ),
        );
        stack(vec![
            service,
            if one_column {
                stack(vec![on, off])
            } else {
                Grid::new()
                    .columns([GridLength::STAR, GridLength::STAR])
                    .column_spacing(CARD_GAP)
                    .children((
                        Border::new().grid_column(0).content(on),
                        Border::new().grid_column(1).content(off),
                    ))
            },
        ])
    }

    // ------------------------------------------------------- Diagnostics

    fn diagnostics_page(&self, ctx: &Ctx) -> View {
        let mut items = vec![page_header("Diagnostics", &self.status)];
        items.push(split_row(
            dim("Session log only; nothing here is written to disk."),
            button(ctx, Icon::ClearDone, "Clear", Message::AskRemove(Removal::Log)),
        ));
        items.push(card(stack_spaced(
            4.0,
            vec![strong("Idle check").into(), dim(self.idle_details.clone())],
        )));
        if self.log.is_empty() {
            items.push(card(dim("No events yet.")));
        } else {
            let lines: Vec<View> = self
                .log
                .iter()
                .rev()
                .map(|line| label(line.clone()))
                .collect();
            items.push(card(stack_spaced(6.0, lines)));
        }
        stack(items)
    }

    // ---------------------------------------------------------- Settings

    fn settings_page(&self, ctx: &Ctx) -> View {
        let tabs = SETTINGS_TABS.map(|(id, icon, text)| Tab {
            id,
            label: id.into(),
            name: format!("{id} settings"),
            icon,
            text,
        });
        let tabs = tab_bar(
            ctx,
            &tabs,
            self.settings_tab,
            self.content_width(),
            Message::SettingsTabSelected,
            self.is_dark,
            true,
        );
        let body = match self.settings_tab {
            "Customization" => self.customization_settings(ctx),
            "Data" => self.data_settings(ctx),
            _ => self.general_settings(ctx),
        };
        let footer = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(CARD_GAP)
            .children((
                Border::new()
                    .grid_column(0)
                    .horizontal_alignment(HorizontalAlignment::Right)
                    .vertical_alignment(VerticalAlignment::Center)
                    .content(dim(self.status.clone())),
                // Everything is saved by itself.
                Border::new().grid_column(1).content(View::empty()),
            ));
        stack(vec![
            page_header("Settings", ""),
            tabs,
            KeyedTab::wrap(self.settings_tab, body),
            footer,
        ])
    }

    fn general_settings(&self, ctx: &Ctx) -> View {
        columns(
            self.content_width(),
            2,
            vec![
                setting(
                    "Start with Windows",
                    "Open the app when you sign in.",
                    switch(
                        "Start with Windows",
                        self.settings.start_with_windows,
                        ctx.callback(Message::SetStartWithWindows),
                    ),
                ),
                setting(
                    "Start minimized",
                    "In the tray if Minimize to tray is on.",
                    switch(
                        "Start minimized",
                        self.settings.start_minimized,
                        ctx.callback(Message::SetStartMinimized),
                    ),
                ),
                setting(
                    "Close to tray",
                    "Keep running when the window is closed.",
                    switch(
                        "Close to tray",
                        self.settings.close_to_tray,
                        ctx.callback(Message::SetCloseToTray),
                    ),
                ),
                setting(
                    "Minimize to tray",
                    "Hide the window when it is minimized.",
                    switch(
                        "Minimize to tray",
                        self.settings.minimize_to_tray,
                        ctx.callback(Message::SetMinimizeToTray),
                    ),
                ),
                setting(
                    "Check for updates",
                    "Look for a new version when the app starts.",
                    switch(
                        "Check for updates",
                        self.settings.check_updates,
                        ctx.callback(Message::SetCheckUpdates),
                    ),
                ),
                setting(
                    "Install updates automatically",
                    "Without asking, when a new version is found.",
                    switch(
                        "Install updates automatically",
                        self.settings.auto_update,
                        ctx.callback(Message::SetAutoUpdate),
                    ),
                ),
                self.update_setting(ctx),
            ],
        )
    }

    fn update_setting(&self, ctx: &Ctx) -> View {
        let note = if self.update_note.is_empty() {
            format!("Version {}", env!("CARGO_PKG_VERSION"))
        } else {
            format!(
                "Version {} · {}",
                env!("CARGO_PKG_VERSION"),
                self.update_note
            )
        };
        let action = match &self.update {
            Some(release) => command(
                ctx,
                Icon::Download,
                &format!("Install {}", release.version),
                Some(ButtonStyle::Accent),
                !self.update_busy,
                Message::InstallUpdate,
            ),
            None => command(
                ctx,
                Icon::Refresh,
                "Check now",
                None,
                !self.update_busy,
                Message::CheckUpdates,
            ),
        };
        setting("Updates", &note, action)
    }

    fn customization_settings(&self, ctx: &Ctx) -> View {
        let modes = [
            ("light", "Light", Icon::Light, 30.0),
            ("system", "System", Icon::System, 46.0),
            ("dark", "Dark", Icon::Dark, 29.0),
        ]
        .map(|(id, label, icon, text)| Tab {
            id,
            label: label.into(),
            name: format!("{label} mode"),
            icon,
            text,
        });
        // As wide as its names need in the chosen font.
        let bar = 104.0 + layout::text_width(105.0) + 32.0;
        let appearance = Border::new().width(bar).content(tab_bar(
            ctx,
            &modes,
            &self.settings.theme,
            bar,
            Message::SetTheme,
            self.is_dark,
            false,
        ));
        let fonts = &crate::fonts::FONTS;
        let selected = fonts
            .iter()
            .position(|font| font.id == self.settings.font)
            .unwrap_or_default();
        // Filled by the framework, so every name is shown in its own font. The
        // box hides its own text, see windows-reactor; the app's font is the
        // chosen one.
        let font = Grid::new().width(CONTROL_WIDTH).children((
            ComboBox::new()
                .automation_id(format!("fonts-{selected}"))
                .automation_name("Font")
                .width(CONTROL_WIDTH)
                .on_selection_changed(ctx.callback(move |index: Option<usize>| {
                    index
                        .and_then(|index| fonts.get(index))
                        .map_or(Message::Nothing, |font| Message::SetFont(font.id))
                })),
            Border::new()
                .automation_id("overlay")
                .margin(Thickness::new(12.0, 0.0, 36.0, 0.0))
                .horizontal_alignment(HorizontalAlignment::Left)
                .vertical_alignment(VerticalAlignment::Center)
                .content(middle(fonts.get(selected).map_or("", |font| font.name))),
        ));
        let library = self.settings.icon_pack.as_str();
        let both = icons::has_both_types(library);
        stack(vec![
            columns(
                self.content_width(),
                2,
                vec![
                    setting("Appearance", "", appearance),
                    setting("Font", "", font),
                    setting(
                        "Icon library",
                        "",
                        choice(
                            ctx,
                            "Icon library",
                            &icons::LIBRARIES,
                            library,
                            true,
                            Message::SetIconLibrary,
                        ),
                    ),
                    setting(
                        "Icon type",
                        "",
                        choice(
                            ctx,
                            "Icon type",
                            &icons::TYPES,
                            if both {
                                &self.settings.icon_type
                            } else {
                                "outline"
                            },
                            both,
                            Message::SetIconType,
                        ),
                    ),
                ],
            ),
            self.accent_colors(ctx),
            self.tray_icons(ctx),
        ])
    }

    /// Card with a name and one button per choice, spread over the width.
    fn swatches(
        &self,
        ctx: &Ctx,
        title: &str,
        // Name, whether it is chosen, what it does, and its look.
        choices: Vec<(String, bool, Message, View)>,
    ) -> View {
        const NARROWEST: f64 = 44.0;
        // The same for all cards, so their buttons are in line.
        let most = settings::ACCENT_PRESETS.len() + 1;
        let name_width = layout::text_width(62.0);
        let width = self.content_width() - 42.0 - name_width - 24.0;
        let per_row = if width >= NARROWEST * most as f64 {
            most
        } else {
            most.div_ceil(2)
        };
        let rows = choices.len().div_ceil(per_row);
        let swatches = choices
            .into_iter()
            .enumerate()
            .map(|(index, (name, active, message, fill))| {
                // The ring lies on top, so the picture keeps its size.
                let ring = Border::new()
                    .automation_id("overlay")
                    .corner_radius(6.0)
                    .border_brush(ThemeBrush::PrimaryText)
                    .border_thickness(if active { 2.0 } else { 0.0 })
                    .content(View::empty());
                let button = Button::new()
                    .style(ButtonStyle::Subtle)
                    .automation_name(if active {
                        format!("{name}, selected")
                    } else {
                        name.clone()
                    })
                    .min_width(0.0)
                    .height(SWATCH)
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .horizontal_content_alignment(HorizontalAlignment::Stretch)
                    .on_click(ctx.message(message))
                    .content(
                        Border::new()
                            // Covers the padding and border of the button.
                            .margin(Thickness::new(-12.0, -6.0, -12.0, -7.0))
                            .height(SWATCH)
                            .content(Grid::new().children((fill, ring))),
                    )
                    .tooltip(name);
                KeyedView::new(
                    index as u64,
                    Border::new()
                        .grid_column((index % per_row) as i32)
                        .grid_row((index / per_row) as i32)
                        .content(button),
                )
            })
            .collect::<Vec<_>>();
        let swatches = Grid::new()
            .columns(vec![GridLength::STAR; per_row])
            .rows(vec![GridLength::Auto; rows])
            .column_spacing(8.0)
            .row_spacing(8.0)
            .keyed_children(swatches);
        card(
            Grid::new()
                .columns([GridLength::Pixel(name_width), GridLength::STAR])
                .column_spacing(24.0)
                .children((
                    cell(0, middle(title)),
                    Border::new().grid_column(1).content(swatches),
                )),
        )
    }

    /// All accent colors and the custom one.
    fn accent_colors(&self, ctx: &Ctx) -> View {
        let current = configured_accent(&self.settings);
        let mut custom = true;
        let mut choices = Vec::new();
        for (name, value) in settings::ACCENT_PRESETS {
            let (r, g, b) = AppSettings::parse_accent(value).unwrap_or_default();
            let color = Color::rgb(r, g, b);
            let active = color == current;
            custom &= !active;
            choices.push((
                name.to_owned(),
                active,
                Message::SetAccent(color),
                Border::new()
                    .corner_radius(6.0)
                    .background(color)
                    .content(View::empty()),
            ));
        }
        choices.push((
            "Custom color".into(),
            custom,
            Message::OpenColorPicker,
            Border::new().corner_radius(6.0).content(
                Image::new()
                    .source_data(EncodedImage::from_static(include_bytes!(
                        "../../assets/images/rainbow.png"
                    )))
                    .height(SWATCH)
                    .stretch(Stretch::Fill),
            ),
        ));
        self.swatches(ctx, "Accent", choices)
    }

    fn tray_icons(&self, ctx: &Ctx) -> View {
        let current = crate::tray_icons::find(&self.settings.tray_icon).id;
        let choices = crate::tray_icons::TRAY_ICONS
            .iter()
            .map(|icon| {
                let picture = Image::new()
                    .source_data(EncodedImage::from_static(if self.is_dark {
                        icon.light
                    } else {
                        icon.dark
                    }))
                    .width(20.0)
                    .height(20.0)
                    .horizontal_alignment(HorizontalAlignment::Center)
                    .vertical_alignment(VerticalAlignment::Center);
                (
                    format!("{} tray icon", icon.name),
                    icon.id == current,
                    Message::SetTrayIcon(icon.id),
                    Border::new()
                        .corner_radius(6.0)
                        .background(ThemeBrush::CardBackground)
                        .content(picture),
                )
            })
            .collect();
        self.swatches(ctx, "Tray icon", choices)
    }

    fn data_settings(&self, ctx: &Ctx) -> View {
        stack(vec![
            setting(
                "App data folder",
                "Preferences, the TVs, encrypted pairing tokens, and the window placement.",
                button(ctx, Icon::Folder, "Open folder", Message::OpenDataFolder),
            ),
            setting(
                "Export user data",
                "Settings, TVs, and pairing tokens, in a file locked with a password.",
                button(ctx, Icon::Save, "Export", Message::ExportData),
            ),
            setting(
                "Import user data",
                "Replaces the current data with an exported file. The app restarts.",
                button(ctx, Icon::File, "Import", Message::ImportData),
            ),
            setting(
                "Reset settings",
                "Restores every preference to its default. TVs and pairing tokens are kept.",
                button(ctx, Icon::Refresh, "Reset", Message::ResetPreferences),
            ),
        ])
    }

    // ----------------------------------------------------------- Dialogs

    fn export_dialog(&self, ctx: &Ctx) -> View {
        let password = &self.data_password;
        let confirm = &self.data_password_confirm;
        let different = !confirm.is_empty() && password != confirm;
        dialog(Dialog {
            open: self.export_dialog,
            title: "Export user data",
            width: 420.0,
            content: stack_spaced(
                12.0,
                vec![
                    label(
                        "The file includes your TV pairing tokens, encrypted with this password. Without it, the file cannot be opened.",
                    ),
                    named(
                        "Password",
                        PasswordBox::new()
                            .automation_name("Export password")
                            .password(password)
                            .on_password_changed(ctx.callback(Message::DataPassword)),
                    ),
                    named(
                        "Confirm password",
                        PasswordBox::new()
                            .automation_name("Confirm export password")
                            .password(confirm)
                            .on_password_changed(ctx.callback(Message::DataPasswordConfirm)),
                    ),
                    if different {
                        middle_dim("The passwords do not match").into()
                    } else {
                        View::empty()
                    },
                ],
            ),
            primary: Some((
                Icon::Save,
                "Export",
                !password.is_empty() && password == confirm,
            )),
            close: "Cancel",
            closed: ctx.callback(Message::ExportDialogClosed),
        })
    }

    fn import_dialog(&self, ctx: &Ctx) -> View {
        let name = self
            .import_file
            .as_ref()
            .and_then(|file| file.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        dialog(Dialog {
            open: self.import_file.is_some(),
            title: "Import user data?",
            width: 420.0,
            content: stack_spaced(
                12.0,
                vec![
                    label(format!(
                        "Settings, TVs, and pairing tokens are replaced with those in “{name}”. The app restarts."
                    )),
                    named(
                        "Password",
                        PasswordBox::new()
                            .automation_name("Import password")
                            .password(&self.data_password)
                            .on_password_changed(ctx.callback(Message::DataPassword)),
                    ),
                ],
            ),
            primary: Some((Icon::File, "Import", !self.data_password.is_empty())),
            close: "Cancel",
            closed: ctx.callback(Message::ImportDialogClosed),
        })
    }

    pub(super) fn dialogs(&self, ctx: &Ctx) -> Vec<View> {
        vec![
            dialog(Dialog {
                open: self.confirm_reset_preferences,
                title: "Reset settings?",
                width: 400.0,
                content: label(
                    "All preferences will be restored to their defaults. This cannot be undone.",
                ),
                primary: Some((Icon::Refresh, "Reset", true)),
                close: "Cancel",
                closed: ctx.callback(Message::ResetDialogClosed),
            }),
            self.export_dialog(ctx),
            self.import_dialog(ctx),
            self.exception_dialog(ctx),
            self.screens_dialog(ctx),
            self.preset_dialog(ctx),
            self.device_dialog(ctx),
            self.remove_device_dialog(ctx),
            self.remove_item_dialog(ctx),
            View::component::<ColorPicker>(PickerInput {
                color: self.color_pick,
                closed: ctx.callback(Message::ColorPicked),
            }),
        ]
    }
}

/// Heading of a group of cards.
fn group_title(title: &str) -> View {
    TextBlock::new()
        .text(title)
        .font_size(16.0)
        .font_weight(FontWeight::SEMI_BOLD)
        .into()
}

/// A length of time in words, such as "90 seconds" or "15 minutes".
fn duration_text(seconds: u32) -> String {
    match seconds {
        60 => "1 minute".into(),
        _ if seconds.is_multiple_of(60) => format!("{} minutes", seconds / 60),
        1 => "1 second".into(),
        _ => format!("{seconds} seconds"),
    }
}

/// Remounts the settings body when the tab changes, so a field never shows
/// the value of another tab's field.
struct KeyedTab;
impl KeyedTab {
    fn wrap(tab: &'static str, body: View) -> View {
        StackPanel::new().keyed_children([KeyedView::new(tab, body)])
    }
}
/// "HDMI1" as the TV names an input, "HDMI 1" as shown.
fn input_name(input: &str) -> String {
    match input.strip_prefix("HDMI") {
        Some(number) => format!("HDMI {number}"),
        None => input.to_string(),
    }
}

/// Name under a vertical slider, centred; on more lines when it does not fit
/// in the slider's column.
fn fader_label(name: &str, width: f64) -> View {
    // Rough width of 13 px text in Segoe UI.
    let fits = |text: &str| layout::text_width(text.chars().count() as f64 * 6.6) <= width - 6.0;
    let lines: Vec<String> = if fits(name) {
        vec![name.to_string()]
    } else {
        name.split(' ').map(str::to_string).collect()
    };
    StackPanel::new()
        .horizontal_alignment(HorizontalAlignment::Center)
        .keyed_children(lines.into_iter().enumerate().map(|(index, line)| {
            KeyedView::new(
                index as u64,
                middle_dim(line)
                    .font_size(13.0)
                    .max_lines(1)
                    .horizontal_alignment(HorizontalAlignment::Center),
            )
        }))
        .into()
}

/// Items in a grid of two equally wide columns, row by row.
fn pairs(items: Vec<View>) -> View {
    let mut rows = Vec::new();
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        let cells: Vec<KeyedView> = items
            .by_ref()
            .take(2)
            .enumerate()
            .map(|(index, item)| KeyedView::new(index as u64, Border::new().grid_column(index as i32).content(item)))
            .collect();
        rows.push(
            Grid::new()
                .columns([GridLength::STAR, GridLength::STAR])
                .column_spacing(CARD_GAP)
                .keyed_children(cells)
                .into(),
        );
    }
    stack(rows)
}

/// A square, quiet button with only a symbol, as on the exception cards.
fn icon_button(ctx: &Ctx, icon: Icon, label: String, msg: Message) -> View {
    Button::new()
        .style(ButtonStyle::Subtle)
        .automation_name(label.clone())
        .min_width(0.0)
        .width(32.0)
        .height(32.0)
        .on_click(ctx.message(msg))
        .content(padded(0.0, small_icon(icon)))
        .tooltip(label)
        .into()
}

/// A card that is one big button, with only a symbol and its name, to add
/// an item to a grid of cards.
fn add_card(ctx: &Ctx, label: &str, msg: Message) -> View {
    Border::new()
        .background(ThemeBrush::CardBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(1.0)
        .corner_radius(8.0)
        .content(
            Button::new()
                .style(ButtonStyle::Subtle)
                .automation_name(label)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .vertical_alignment(VerticalAlignment::Stretch)
                .min_height(BAR_HEIGHT + 34.0)
                .on_click(ctx.message(msg))
                .content(horizontal(10.0, vec![sized_icon(Icon::Add, 18.0), middle(label).into()])),
        )
        .into()
}

/// The keys of a shortcut as key caps joined by plus signs.
fn key_caps(keys: Vec<String>) -> View {
    let mut items: Vec<View> = Vec::new();
    for (index, key) in keys.into_iter().enumerate() {
        if index > 0 {
            items.push(middle_dim("+").font_size(12.0).into());
        }
        items.push(
            Border::new()
                .min_width(24.0)
                .height(24.0)
                .padding(Thickness::xy(7.0, 0.0))
                .corner_radius(4.0)
                .background(ThemeBrush::ControlFill)
                .border_brush(ThemeBrush::ControlStroke)
                .border_thickness(Thickness::new(1.0, 1.0, 1.0, 2.0))
                .vertical_alignment(VerticalAlignment::Center)
                .content(
                    middle(key)
                        .font_size(12.0)
                        .font_weight(FontWeight::SEMI_BOLD)
                        .horizontal_alignment(HorizontalAlignment::Center),
                )
                .into(),
        );
    }
    horizontal(4.0, items)
}