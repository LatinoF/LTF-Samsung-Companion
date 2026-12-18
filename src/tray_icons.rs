//! Icons for the notification area, made from the TV and monitor symbols of
//! the bundled icon libraries. Licenses are in assets/licenses.

pub struct TrayIcon {
    pub id: &'static str,
    pub name: &'static str,
    /// Opacity of every pixel, in each size of `SIZES` after another.
    mask: &'static [u8],
    /// Pictures for dark and for light backgrounds.
    pub light: &'static [u8],
    pub dark: &'static [u8],
}

const SIZES: [usize; 7] = [16, 20, 24, 28, 32, 40, 48];

macro_rules! icon {
    ($id:literal, $name:literal) => {
        TrayIcon {
            id: $id,
            name: $name,
            mask: include_bytes!(concat!("../assets/tray/", $id, ".mask")),
            light: include_bytes!(concat!("../assets/tray/", $id, "-light.png")),
            dark: include_bytes!(concat!("../assets/tray/", $id, "-dark.png")),
        }
    };
}

/// The first one is the default.
pub static TRAY_ICONS: [TrayIcon; 13] = [
    icon!("tv-filled", "Filled TV"),
    icon!("tv", "TV"),
    icon!("tv-antenna", "TV with antenna"),
    icon!("tv-antenna-filled", "Filled TV with antenna"),
    icon!("tv-antenna-rounded", "Rounded TV with antenna"),
    icon!("tv-wide", "Wide TV"),
    icon!("tv-framed", "Framed TV"),
    icon!("monitor-filled", "Filled monitor"),
    icon!("monitor", "Monitor"),
    icon!("monitor-solid", "Solid monitor"),
    icon!("monitor-framed", "Framed monitor"),
    icon!("monitor-stand", "Monitor on a stand"),
    icon!("monitor-rounded", "Rounded monitor"),
];

pub fn find(id: &str) -> &'static TrayIcon {
    TRAY_ICONS
        .iter()
        .find(|icon| icon.id == id)
        .unwrap_or(&TRAY_ICONS[0])
}

impl TrayIcon {
    /// Size and opacities of the smallest picture that is large enough.
    pub fn mask(&self, wanted: usize) -> (usize, &'static [u8]) {
        let mut start = 0;
        for size in SIZES {
            let end = start + size * size;
            if size >= wanted || size == SIZES[SIZES.len() - 1] {
                return (size, &self.mask[start..end]);
            }
            start = end;
        }
        unreachable!()
    }
}