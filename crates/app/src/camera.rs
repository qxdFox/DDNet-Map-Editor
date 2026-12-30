//! Which part of the world the window shows. Follows DDNet, including group parallax.

use ddmap::GroupProps;
use session::net::View;

#[derive(Clone)]
pub struct Camera {
    pub position: [f32; 2],
    /// Moves the picture without affecting parallax (shift + pan)
    pub shift: [f32; 2],
    pub zoom: f32,
    /// Zooms every group like the game does: the less a background moves, the less it zooms.
    pub preview_zoom: bool,
    target_zoom: f32,
    max_zoom: f32,
    /// Point of the window to zoom into, from 0 to 1
    anchor: [f32; 2],
}

/// DDNet's limits. Bigger maps can be zoomed out further, see [`Camera::set_map_size`].
const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 20.0;

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: [0.0; 2],
            shift: [0.0; 2],
            zoom: 2.0,
            preview_zoom: false,
            target_zoom: 2.0,
            max_zoom: MAX_ZOOM,
            anchor: [0.5; 2],
        }
    }
}

/// Size of the visible world without zoom.
pub fn screen_size(aspect: f32) -> [f32; 2] {
    let height = (1150.0f32 * 1000.0 / aspect).sqrt();
    let scale = (1500.0 / (height * aspect)).min(1050.0 / height).min(1.0);
    [height * aspect * scale, height * scale]
}

impl Camera {
    /// The default zoom of the game
    pub fn ingame(position: [f32; 2]) -> Self {
        Self {
            position,
            preview_zoom: true,
            zoom: 1.0,
            target_zoom: 1.0,
            ..Self::default()
        }
    }

    /// World rectangle that the whole window shows: x, y, width, height.
    pub fn view(&self, group: &GroupProps, aspect: f32) -> [f32; 4] {
        let zoom = match self.preview_zoom {
            true => {
                let share = group.parallax[0].max(group.parallax[1]).clamp(0, 100);
                1.0 + (self.zoom - 1.0) * share as f32 / 100.0
            }
            false => self.zoom,
        };
        let size = screen_size(aspect).map(|s| s * zoom);
        let [x, y] = [0, 1].map(|i| {
            group.offset[i] as f32
                + self.position[i] * group.parallax[i] as f32 / 100.0
                + self.shift[i]
                - size[i] / 2.0
        });
        [x, y, size[0], size[1]]
    }

    /// Allows zooming out until the map, whose size is given in world units, fills less than half
    /// of the window. So it can be seen completely, also when it is not in the center.
    pub fn set_map_size(&mut self, size: [f32; 2], aspect: f32) {
        let screen = screen_size(aspect);
        let fitting = (size[0] / screen[0]).max(size[1] / screen[1]);
        self.max_zoom = MAX_ZOOM.max(fitting * 2.5);
    }

    pub fn zoom_by(&mut self, factor: f32, anchor: [f32; 2]) {
        self.target_zoom = (self.target_zoom * factor).clamp(MIN_ZOOM, self.max_zoom);
        self.anchor = anchor;
    }

    /// Zooms around the middle.
    pub fn zoom_to(&mut self, zoom: f32) {
        self.target_zoom = zoom.clamp(MIN_ZOOM, self.max_zoom);
        self.anchor = [0.5; 2];
    }

    pub fn refocus(&mut self, position: [f32; 2]) {
        self.position = position;
        self.shift = [0.0; 2];
    }

    pub fn reset_zoom(&mut self) {
        self.shift = [0.0; 2];
        self.target_zoom = 1.0;
        self.anchor = [0.5; 2];
    }

    pub fn shared(&self, following: Option<u32>) -> View {
        View {
            position: self.position,
            shift: self.shift,
            zoom: self.zoom,
            following,
        }
    }

    /// Shows what somebody else sees. `last` is what this has shown before. If the camera is not
    /// there any more, the user has moved it, which ends this. Returns whether it goes on.
    pub fn follow(&mut self, last: Option<View>, to: View) -> bool {
        let here = self.shared(last.and_then(|l| l.following));
        if last.is_some_and(|last| last != here || self.zoom != self.target_zoom) {
            return false;
        }
        (self.position, self.shift) = (to.position, to.shift);
        (self.zoom, self.target_zoom) = (to.zoom, to.zoom);
        true
    }

    /// Advances the zoom animation. Returns whether it is still running.
    pub fn animate(&mut self, seconds: f32, aspect: f32) -> bool {
        if self.zoom == self.target_zoom {
            return false;
        }
        let old = self.zoom;
        self.zoom = self.target_zoom + (old - self.target_zoom) * (-seconds * 18.0).exp();
        if (self.zoom / self.target_zoom - 1.0).abs() < 0.002 {
            self.zoom = self.target_zoom;
        }
        let size = screen_size(aspect);
        for i in 0..2 {
            // Keeps the point under the mouse in place.
            self.position[i] += (self.anchor[i] - 0.5) * size[i] * (old - self.zoom);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_the_view_ends_following() {
        let mut other = Camera {
            position: [50.0, 70.0],
            zoom: 3.0,
            ..Default::default()
        };
        let first = other.shared(Some(5));
        other.position = [90.0, 70.0];
        let second = other.shared(Some(5));
        let moves: [fn(&mut Camera); 3] = [
            |c| c.position[0] += 1.0,
            |c| c.shift[1] += 1.0,
            |c| c.zoom_by(1.1, [0.5; 2]),
        ];
        for by in moves {
            let mut camera = Camera::default();
            assert!(camera.follow(None, first));
            assert!(camera.follow(Some(first), second));
            assert!(!camera.animate(0.1, 1.5));
            assert_eq!(camera.shared(Some(5)), second);
            by(&mut camera);
            let moved = camera.shared(None);
            assert!(!camera.follow(Some(second), first));
            assert_eq!(camera.shared(None), moved);
        }
    }

    #[test]
    fn maps_of_any_size_can_be_seen_completely() {
        let (group, aspect) = (GroupProps::default(), 16.0 / 9.0);
        for size in [
            [1600.0, 1600.0],
            [320_000.0, 64_000.0],
            [32_000.0, 320_000.0],
        ] {
            let mut camera = Camera::default();
            camera.set_map_size(size, aspect);
            camera.zoom_by(1e9, [0.5; 2]);
            while camera.animate(0.016, aspect) {}
            let [x, y, w, h] = camera.view(&group, aspect);
            // The camera is still at the corner of the map, where it starts.
            assert!(x <= 0.0 && y <= 0.0 && x + w >= size[0] && y + h >= size[1]);
            assert!(camera.zoom >= MAX_ZOOM);
        }
    }

    #[test]
    fn the_preview_zooms_backgrounds_less() {
        let aspect = 16.0 / 9.0;
        let width = |preview_zoom, parallax| {
            let camera = Camera {
                zoom: 3.0,
                preview_zoom,
                ..Default::default()
            };
            let group = GroupProps {
                parallax,
                ..Default::default()
            };
            camera.view(&group, aspect)[2] / screen_size(aspect)[0]
        };
        for parallax in [[0, 0], [50, 20], [100, 100]] {
            assert_eq!(width(false, parallax), 3.0);
        }
        assert_eq!(width(true, [0, 0]), 1.0);
        assert_eq!(width(true, [50, 20]), 2.0);
        assert_eq!(width(true, [100, 100]), 3.0);
        assert_eq!(width(true, [300, -5]), 3.0);
        assert_eq!(width(true, [-50, -5]), 1.0);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_mouse() {
        let (group, aspect, anchor) = (GroupProps::default(), 16.0 / 9.0, [0.8, 0.3]);
        let mut camera = Camera {
            position: [500.0, -200.0],
            ..Default::default()
        };
        let world = |c: &Camera| {
            let v = c.view(&group, aspect);
            [0, 1].map(|i| v[i] + v[i + 2] * anchor[i])
        };
        let before = world(&camera);
        camera.zoom_by(0.25, anchor);
        while camera.animate(0.016, aspect) {}
        assert_eq!(camera.zoom, 0.5);
        let after = world(&camera);
        assert!(
            (0..2).all(|i| (before[i] - after[i]).abs() < 0.1),
            "{before:?} {after:?}"
        );
    }
}
