//! Which part of the world the window shows. Follows DDNet, including group parallax.

use ddmap::GroupProps;

pub struct Camera {
    pub position: [f32; 2],
    /// Moves the picture without affecting parallax (shift + pan)
    pub shift: [f32; 2],
    pub zoom: f32,
    target_zoom: f32,
    /// Point of the window to zoom into, from 0 to 1
    anchor: [f32; 2],
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: [0.0; 2],
            shift: [0.0; 2],
            zoom: 2.0,
            target_zoom: 2.0,
            anchor: [0.5; 2],
        }
    }
}

/// Size of the visible world without zoom.
fn screen_size(aspect: f32) -> [f32; 2] {
    let height = (1150.0f32 * 1000.0 / aspect).sqrt();
    let scale = (1500.0 / (height * aspect)).min(1050.0 / height).min(1.0);
    [height * aspect * scale, height * scale]
}

impl Camera {
    /// World rectangle that the whole window shows: x, y, width, height.
    pub fn view(&self, group: &GroupProps, aspect: f32) -> [f32; 4] {
        let size = screen_size(aspect).map(|s| s * self.zoom);
        let [x, y] = [0, 1].map(|i| {
            group.offset[i] as f32
                + self.position[i] * group.parallax[i] as f32 / 100.0
                + self.shift[i]
                - size[i] / 2.0
        });
        [x, y, size[0], size[1]]
    }

    pub fn zoom_by(&mut self, factor: f32, anchor: [f32; 2]) {
        self.target_zoom = (self.target_zoom * factor).clamp(0.1, 20.0);
        self.anchor = anchor;
    }

    pub fn reset_zoom(&mut self) {
        self.shift = [0.0; 2];
        self.target_zoom = 1.0;
        self.anchor = [0.5; 2];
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
