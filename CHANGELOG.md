## v1.9.19 - 2026-12-20
- **Type:** patch
- **Description:** TV picture off: input right after the Picture Off key no longer sends an Exit the TV ignores while switching; that Exit waits until the TV has switched (2 s after the key), and later input brings the picture back at once. The log says which keys were sent.

## v1.9.18 - 2026-12-20
- **Type:** patch
- **Description:** While an exception or a rule keeps a screen on, that screen counts as in use; when it stops (such as a fullscreen video that ends), the idle time starts from then instead of turning the screen black at once.

## v1.9.17 - 2026-12-20
- **Type:** patch
- **Description:** In the tray the app frees its page, stops polling the TVs for the screen and the Diagnostics text, and gives its memory back to Windows (about 130 MB down to about 12 MB in use); it draws the page again when reopened.

## v1.9.16 - 2026-12-20
- **Type:** patch
- **Description:** Dashboard TV card: no state dot and text; the Turn on / Turn off button sits at the right edge of the card.

## v1.9.15 - 2026-12-20
- **Type:** patch
- **Description:** Dashboard TV card: a list to choose the TV (the first one by default) instead of its name, with a Turn on / Turn off button next to it that follows the TV's state.

## v1.9.14 - 2026-12-20
- **Type:** patch
- **Description:** Automations: the TV name sits right after the name of the preset or toggle, in parentheses.

## v1.9.13 - 2026-12-20
- **Type:** patch
- **Description:** TV card: no divider line under the TV, and the space between the TV and the control panels is the same as between the panels.

## v1.9.12 - 2026-12-20
- **Type:** patch
- **Description:** Devices page: the title shows the number of TVs, "Devices (N)", with the Add TV button on the same line.

## v1.9.11 - 2026-12-20
- **Type:** patch
- **Description:** Every delete button asks for confirmation first: exceptions, presets, toggles and clearing the log, as removing a TV already did.

## v1.9.10 - 2026-12-20
- **Type:** patch
- **Description:** The panels inside the TV card use the same spacing as every other card in the app.

## v1.9.9 - 2026-12-20
- **Type:** patch
- **Description:** Uniform padding: cards have the same padding on every side (16), the page content the same margin on every side (32), and the preset settings box 12 on every side.

## v1.9.8 - 2026-12-20
- **Type:** patch
- **Description:** Same spacing between rows and columns in every section of every page (one card gap of 10 across all pages); the Dashboard TV card and right column keep a fixed size.

## v1.9.7 - 2026-12-20
- **Type:** patch
- **Description:** Dashboard redesigned: the TV with Brightness, Game mode, Peak brightness, Contrast enhancer and Energy saving on the left; protection switch with what keeps the TV on, Start now, and the presets in a scrolling list on the right, both columns ending on the same line.

## v1.9.6 - 2026-12-19
- **Type:** patch
- **Description:** Diagnostics idle check shows only the current settings at work: idle time against the limit, each running exception with its chosen conditions and effect, the general rules that are on, and each protected screen's outcome.

## v1.9.5 - 2026-12-19
- **Type:** patch
- **Description:** Diagnostics: the apps asking Windows to keep the display on are labelled as such, and the idle check shows what protection decides for each screen.

## v1.9.4 - 2026-12-19
- **Type:** patch
- **Description:** The TV's permission for the remote channel is saved, so it stops asking to allow the app each time the picture turns off (protection and the Panel toggle).

## v1.9.3 - 2026-12-19
- **Type:** patch
- **Description:** An app with an exception follows only its exception, not the general fullscreen and video rules; "In front" means on top of its screen, even with the focus on another screen.

## v1.9.2 - 2026-12-19
- **Type:** patch
- **Description:** Presets moved into the Automations page (was Automation) with Toggles, Presets and Windows Events tabs; cards no longer show results or states, toggles have a Toggle button.

## v1.9.1 - 2026-12-19
- **Type:** patch
- **Description:** Keys to the TV's remote channel work again (its self-signed certificate was refused), fixing the Panel toggle and TV picture off protection; shortcuts accept a single key such as F24.

## v1.9.0 - 2026-12-19
- **Type:** minor
- **Description:** New Presets page: presets set several TV settings at once, toggles switch one setting (power, panel, game mode, energy saving), each with a shortcut that works anywhere in Windows.
- **Notes:** The panel toggle keeps the panel off until pressed again; mouse and keyboard do not bring it back, and protection leaves that TV alone meanwhile.

## v1.8.10 - 2026-12-19
- **Type:** patch
- **Description:** Protection page: the settings group is titled Settings instead of a second Protection.

## v1.8.9 - 2026-12-19
- **Type:** patch
- **Description:** Protection page: columns as far apart as rows; Add exception is a card like the exceptions, with only its icon and label.

## v1.8.8 - 2026-12-19
- **Type:** patch
- **Description:** Switches no longer show On/Off next to them and line up with the other controls.

## v1.8.7 - 2026-12-19
- **Type:** patch
- **Description:** Protection page reorganized: Protection and "Keep a screen on while" side by side, Exceptions below as a two-column grid, screens moved to a dialog opened from a button next to the protection switch.

## v1.8.6 - 2026-12-19
- **Type:** patch
- **Description:** New app icon (exe, title bar, taskbar); the protection method setting is now "Protection type" without a description.

## v1.8.5 - 2026-12-19
- **Type:** patch
- **Description:** Protection can darken the TV by turning its picture off (Samsung Picture Off) instead of the black overlay; input on the PC brings the picture back.
- **Notes:** New "Darken the TV with" setting; the overlay stays as fallback and for non-Samsung screens. Lock screen use through the service is not yet tested on real hardware.

## v1.8.4 - 2026-12-19
- **Type:** patch
- **Description:** TV card redesigned as a device panel: screen preview header with TV settings and Turn on/off buttons, option bars for choices, vertical sliders for picture levels, Remove moved into the TV settings dialog.

## v1.8.3 - 2026-12-19
- **Type:** patch
- **Description:** TV card controls redesigned as Settings-style rows in two columns (Picture, Adjustments) with one control width; header without the duplicate On status.

## v1.8.2 - 2026-12-19
- **Type:** patch
- **Description:** TV card header redone (power switch, status on the line under the name, matching icon buttons) and sliders framed like the lists so every control cell looks the same.

## v1.8.1 - 2026-12-19
- **Type:** patch
- **Description:** TV card controls reorganized into one card without collapsible sections: Display, Picture and Adjustments groups with uniform, always visible controls.

## v1.8.0 - 2026-12-19
- **Type:** minor
- **Description:** Burn-in protection now also covers the lock and sign-in screens: the Windows service runs a helper on the secure desktop that shows the black overlay after the same idle time.
- **Notes:** Needs the Windows service on; the Protection page says so when it is off. Not yet tested on a locked PC.

## v1.7.0 - 2026-12-18
- **Type:** minor
- **Description:** TV card gains collapsible Picture mode (mode, color tone, game mode, peak brightness, contrast enhancer, energy saving) and Picture adjustments (contrast, shadow detail, sharpness, color, tint) sections; Automation page explanation text removed.
- **Notes:** Values and ranges measured on the S90F; on a PC input the TV offers only Entertainment and Standard (PC).

## v1.6.0 - 2026-12-18
- **Type:** minor
- **Description:** Optional Windows service (Automation page) runs the power automations even with the app closed, at boot and before forced shutdowns; its log shows in Diagnostics.
- **Notes:** Idle/active stays in the app. Diagnostics times now use local time instead of UTC.

## v1.5.0 - 2026-12-18
- **Type:** minor
- **Description:** Automation rebuilt on real Windows events: new hibernation and sign-out events, paired turn-on/turn-off lists, power state checked before every action, turn-off runs before Windows goes down.
- **Notes:** Restart vs shutdown and sleep vs hibernation are read from the System event log; shutdown, restart and sign-out were not tested live.

## v1.4.0 - 2026-12-18
- **Type:** minor
- **Description:** Devices page rebuilt: TVs found automatically on the network (name, model, MAC filled in), add/edit dialog, one power button that toggles with Wake-on-LAN fallback, live status, brightness and input; remote-key test tools removed.
- **Notes:** Network search is sent from every local interface, since Windows otherwise picks one, often a virtual adapter. State refreshes every 10 seconds while the page is open.

## v1.3.0 - 2026-12-18
- **Type:** minor
- **Description:** TV control over Samsung IP Control (port 1516): pairing, real power on/off, panel brightness slider, HDMI input, state readout; automation uses explicit power commands.
- **Notes:** Without IP Control, Turn OFF only sends KEY_POWER when the TV reports it is on; Turn ON falls back to Wake-on-LAN. Project moved to its own folder, D:\LTF\Projects\LTF Samsung Companion.

## v1.2.6 - 2026-12-18
- **Type:** patch
- **Description:** Exception dialog: square Browse button as tall as the app picker, conditions in three even columns, fixed the Tabler filled video icon.

## v1.2.5 - 2026-12-18
- **Type:** patch
- **Description:** Fixed the app closing at startup: tooltips inside the exception dialog crashed the UI layer.
- **Notes:** Power-request parsing is now overflow-safe, and a panic now writes crash.log and shows an error box.

## v1.2.4 - 2026-12-18
- **Type:** patch
- **Description:** Protection page cleanup: removed the descriptions under settings and headings, idle time is now set in seconds (5 s to 8 h, steps of 5 s; earlier minute values carry over), exception cards show the app's own icon, their condition buttons carry icons and share the card's width evenly, the "Browse" button in the exception dialog is icon-only, and "Add exception" is a plain full-width button. Added Window and Fullscreen icons to all nine icon sets for the conditions.
## v1.2.3 - 2026-12-18
- **Type:** patch
- **Description:** Protection now decides screen by screen: choose which screens to protect (listed by their monitor name), and fullscreen apps, video, and exceptions keep only the screen they are on lit while the others turn black. Fixed the video check, which always failed: power requests are now read through ntdll as LGTV Companion does, and only real video requests count. Fixed fullscreen detection counting hidden system windows. Exception conditions now must all hold (none checked: whenever the app runs). Reorganized the Protection page: a status card that says in words what is happening and why, then "Protection" and "Keep a screen on while" groups on the left and exceptions on the right; the idle check's raw readings moved to Diagnostics.
- **Notes:** The video check needs the app's administrator rights and has not been verified on this PC yet. When a browser has windows on both screens and plays windowed video, both screens stay on, since Windows does not say which window plays.
## v1.2.2 - 2026-12-18
- **Type:** patch
- **Description:** Restyled the Protection page into two columns: controls on the left (status and preview, the protection switch, an idle-timeout stepper, and the ignore options), application exceptions on the right. Exceptions are cards with an on/off switch, edit and remove buttons, and quick condition toggles (Running, In front, Fullscreen, Playing video), followed by an "Add exception" card that opens a dialog to choose an open app from a list or browse for an .exe, set its name, and pick its conditions.
- **Notes:** Exceptions gained an on/off state and remember the chosen file's path; existing exceptions load as on.
## v1.2.1 - 2026-12-18
- **Type:** patch
- **Description:** Fixed the protection overlay staying on screen with no way to remove it: it covered every monitor, the app's own "Stop preview" button included, and nothing dismissed it. Any mouse movement, click, or key press now removes it at once, like a screensaver, both for the preview and for idle protection; the pointer is hidden over the black area.
## v1.2.0 - 2026-12-18
- **Type:** minor
- **Description:** Rebuilt Settings as a 1:1 port of LTF MediaBox's: full-width icon tab bar, two-column setting cards, Appearance as an icon tab bar, a Font list with 11 bundled fonts, Icon library (5) and Icon type choices that drive every icon including the sidebar, accent swatches with a custom-color picker, a choice of 13 TV/monitor tray icons that follow a light or dark taskbar, and a Data tab with open folder, password-encrypted export/import of settings, TVs, and pairing tokens, and reset with confirmation. The window now remembers its position and size, and its title shows the version.
- **Notes:** A Shield icon was added to all nine icon sets for the Protection page; tray icons are made from the bundled libraries' TV and monitor symbols.
## v1.1.0 - 2026-12-18
- **Type:** minor
- **Description:** Restructured Settings into tabs (General, Customization, Data), matching LTF MediaBox's layout; added real theme (light/system/dark) and accent-color customization, previously stored but never applied or exposed in the UI. Added an update system: checks LTF-Samsung-Companion's GitHub releases, verifies the download against its published SHA-256 checksum, and installs it in place, with an opt-in automatic-install toggle. Published the project to a public GitHub repository (LatinoF/LTF-Samsung-Companion).
- **Notes:** Automatic installation restarts the app, which may show the administrator-rights prompt again since this app always runs elevated; manual installation from Settings is unaffected by that, since the user already expects a prompt there.

## v1.0.0 - 2026-12-18
- **Type:** major (initial release)
- **Description:** First build of the Rust rewrite of LTF Samsung Companion, replacing the discarded .NET/WPF build. Full WinUI shell (Dashboard, Devices, Protection, Automation, Diagnostics, Settings) matching LTF MediaBox's visual style; Samsung TV REST/WebSocket client with pairing-token storage; Wake-on-LAN; idle detection (fullscreen, manual screensaver, display-required power requests, per-application exceptions); an exact-black per-monitor overlay as an OLED-protection fallback; a Windows session/power listener driving opt-in automation rules (Wake-on-LAN to turn on, `KEY_POWER` to turn off); a system tray icon with close/minimize-to-tray; and "start with Windows" via a scheduled task.
- **Notes:** Runs elevated (administrator) because idle detection's video-wake-lock check (`CallNtPowerInformation`/`GetPowerRequestList`) requires it. Native panel-off, game mode, pixel shift, logo brightness, and crosshair toggles are not implemented: Samsung's local API does not document them, and they still need to be verified against the real S90F TV, which requires the user to approve an on-screen pairing prompt in person.
