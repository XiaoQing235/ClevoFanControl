use clevo_fan_control::config::{self, Result};
use fltk::{app, prelude::*, window::Window};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(super) const MIN_WIDTH: i32 = 980;
pub(super) const MIN_HEIGHT: i32 = 630;
pub(super) const FILE_NAME: &str = "ClevoFanControl.window.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Placement {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) maximized: bool,
}

impl Placement {
    pub(super) fn load(path: &Path) -> Option<Self> {
        config::read_json(path)
            .ok()
            .filter(|p: &Self| p.width > 0 && p.height > 0)
    }

    pub(super) fn save(self, path: &Path) -> Result<()> {
        let data = serde_json::to_vec(&self).map_err(|error| error.to_string())?;
        config::atomic_write(path, &data)
    }

    pub(super) fn for_startup(saved: Option<Self>, font_size: i32) -> Self {
        let work_areas: Vec<_> = (0..app::screen_count().max(1))
            .map(app::screen_work_area)
            .collect();
        Self::on_work_areas(saved, font_size, &work_areas)
    }

    fn on_work_areas(
        saved: Option<Self>,
        font_size: i32,
        work_areas: &[(i32, i32, i32, i32)],
    ) -> Self {
        let (x, y, screen_width, screen_height) = work_areas[0];
        if let Some(saved) = saved {
            // FLTK stores the client origin. Keep the position if the top of the window is reachable.
            if let Some(&(_, _, width, height)) =
                work_areas.iter().find(|&&(x, y, width, height)| {
                    saved.x <= x + width - 48
                        && saved.x.saturating_add(saved.width) >= x + 48
                        && (y..y + height).contains(&saved.y)
                })
            {
                return Self {
                    width: saved.width.clamp(MIN_WIDTH, width.max(MIN_WIDTH)),
                    height: saved.height.clamp(MIN_HEIGHT, height.max(MIN_HEIGHT)),
                    ..saved
                };
            }
        }
        let default_size = if font_size > 12 {
            (1200, 940)
        } else {
            (1080, 850)
        };
        let (width, height) = saved.map_or(default_size, |saved| (saved.width, saved.height));
        let width = width.clamp(MIN_WIDTH, (screen_width - 16).max(MIN_WIDTH));
        let height = height.clamp(MIN_HEIGHT, (screen_height - 44).max(MIN_HEIGHT));
        Self {
            x: x + (screen_width - width).max(0) / 2,
            y: y + (screen_height - height).max(0) / 2,
            width,
            height,
            maximized: saved.is_some_and(|saved| saved.maximized),
        }
    }

    pub(super) fn observe(self, window: &Window) -> Self {
        if !window.shown() || !window.visible() {
            return self;
        }
        if window.maximize_active() {
            return Self {
                maximized: true,
                ..self
            };
        }
        Self {
            x: window.x(),
            y: window.y(),
            width: window.w(),
            height: window.h(),
            maximized: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_round_trips_and_recovers_when_the_saved_monitor_is_removed() {
        let primary = (0, 0, 1600, 860);
        let left = (-1920, 0, 1920, 1040);
        let placement = Placement {
            x: -1800,
            y: 30,
            width: 1700,
            height: 900,
            maximized: true,
        };
        let bytes = serde_json::to_vec(&placement).unwrap();
        let loaded = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            Placement::on_work_areas(Some(loaded), 16, &[primary, left]),
            placement
        );
        let recovered = Placement::on_work_areas(Some(loaded), 16, &[primary]);
        assert_eq!((recovered.x, recovered.y), (8, 22));
        assert_eq!((recovered.width, recovered.height), (1584, 816));
        assert!(recovered.maximized);
    }
}
