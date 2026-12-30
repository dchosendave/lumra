//! The edge of the screen where the dock stands. Everything about the dock is counted along that edge and up from it,
//! towards the middle of the screen, so one and the same code is right for all three.
use crate::gfx::rect;
use windows::Win32::{Foundation::RECT, Graphics::Direct2D::Common::D2D_RECT_F};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Side {
    #[default]
    Bottom,
    Left,
    Right,
}

/// As they are called in the settings file, and for people.
pub const SIDES: [(&str, &str); 3] = [("left", "Left"), ("bottom", "Bottom"), ("right", "Right")];

impl Side {
    pub fn of(name: &str) -> Self {
        match name {
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Bottom,
        }
    }

    /// The icons stand one below the other.
    pub fn upright(self) -> bool {
        self != Self::Bottom
    }
}

/// The screen, or a picture that lies at its edge, seen from the side where the dock stands.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Floor {
    pub side: Side,
    pub x: f32, // its corner
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Floor {
    /// A picture, or the main screen.
    pub fn new(side: Side, w: f32, h: f32) -> Self {
        Self { side, w, h, ..Default::default() }
    }

    pub fn of(side: Side, s: &RECT) -> Self {
        Self { side, x: s.left as f32, y: s.top as f32, w: (s.right - s.left) as f32, h: (s.bottom - s.top) as f32 }
    }

    /// How long the edge is.
    pub fn long(&self) -> f32 {
        if self.side.upright() { self.h } else { self.w }
    }

    /// x and y of a spot that is so far along the edge and so far up from it.
    pub fn xy(&self, along: f32, up: f32) -> (f32, f32) {
        let (x, y) = match self.side {
            Side::Bottom => (along, self.h - up),
            Side::Left => (up, along),
            Side::Right => (self.w - up, along),
        };
        (self.x + x, self.y + y)
    }

    /// The other way round.
    pub fn back(&self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = (x - self.x, y - self.y);
        match self.side {
            Side::Bottom => (x, self.h - y),
            Side::Left => (y, x),
            Side::Right => (y, self.w - x),
        }
    }

    /// The rectangle from one spot along the edge to another, and from one height to a larger one.
    pub fn area(&self, along: (f32, f32), up: (f32, f32)) -> D2D_RECT_F {
        let (a, b) = (self.xy(along.0, up.0), self.xy(along.1, up.1));
        rect(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
    }
}

/// The same rectangle in whole pixels.
pub fn whole(r: D2D_RECT_F) -> RECT {
    RECT { left: r.left as i32, top: r.top as i32, right: r.right as i32, bottom: r.bottom as i32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_is_always_towards_the_middle() {
        let on = |side| Floor::new(side, 1920.0, 1200.0);
        assert_eq!([Side::Bottom, Side::Left, Side::Right].map(|s| on(s).xy(300.0, 40.0)), [(300.0, 1160.0), (40.0, 300.0), (1880.0, 300.0)]);
        assert_eq!([Side::Bottom, Side::Left, Side::Right].map(|s| on(s).long()), [1920.0, 1200.0, 1200.0]);
        for side in [Side::Bottom, Side::Left, Side::Right] {
            let f = on(side);
            let (x, y) = f.xy(300.0, 40.0);
            assert_eq!(f.back(x, y), (300.0, 40.0));
            let r = f.area((300.0, 350.0), (40.0, 60.0));
            assert_eq!((r.right - r.left, r.bottom - r.top), if side.upright() { (20.0, 50.0) } else { (50.0, 20.0) });
            assert!(r.left < r.right && r.top < r.bottom);
        }
        assert_eq!(whole(on(Side::Right).area((0.0, 1200.0), (0.0, 1.0))), RECT { left: 1919, top: 0, right: 1920, bottom: 1200 });
    }

    #[test]
    fn the_same_on_another_screen() {
        let f = Floor::of(Side::Bottom, &RECT { left: -1920, top: 100, right: 0, bottom: 1180 });
        assert_eq!((f.long(), f.xy(300.0, 40.0), f.back(-1620.0, 1140.0)), (1920.0, (-1620.0, 1140.0), (300.0, 40.0)));
        assert_eq!(whole(f.area((0.0, 1920.0), (0.0, 90.0))), RECT { left: -1920, top: 1090, right: 0, bottom: 1180 });
    }

    #[test]
    fn a_broken_setting_means_the_bottom() {
        assert_eq!(["left", "right", "bottom", "top", ""].map(Side::of), [Side::Left, Side::Right, Side::Bottom, Side::Bottom, Side::Bottom]);
        assert!(SIDES.iter().filter(|s| Side::of(s.0) != Side::Bottom).count() == 2);
    }
}
