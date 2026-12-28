//! The marks of a photo and how they change. Knows nothing about the screen.

use aedes_domain::lab::{MAX_MARKS, Mark, Photo};

const STEPS: usize = 100;

/// A place in the photo, or on the screen.
pub type Place = (f64, f64);

/// Whole pixels. Photos are far smaller than what fits.
#[allow(clippy::cast_possible_truncation)]
pub fn whole(value: f64) -> i32 {
    value.round() as i32
}

pub fn point(at: Place, photo: &Photo) -> Mark {
    Mark { x: whole(at.0).clamp(0, photo.width), y: whole(at.1).clamp(0, photo.height), size: None }
}

/// The box between two opposite corners, inside the photo and at least one pixel wide.
pub fn frame(a: Place, b: Place, photo: &Photo) -> Mark {
    let side = |a: f64, b: f64, limit: i32| {
        let start = whole(a.min(b)).clamp(0, limit - 1);
        (start, whole(a.max(b)).clamp(start + 1, limit) - start)
    };
    let ((x, width), (y, height)) = (side(a.0, b.0, photo.width), side(a.1, b.1, photo.height));
    Mark { x, y, size: Some((width, height)) }
}

/// A box of this size with its middle here, moved inside when it would be cut.
pub fn centered(at: Place, (width, height): (i32, i32), photo: &Photo) -> Mark {
    let (width, height) = (width.clamp(1, photo.width), height.clamp(1, photo.height));
    let corner = (at.0 - f64::from(width) / 2.0, at.1 - f64::from(height) / 2.0);
    shift(&Mark { x: 0, y: 0, size: Some((width, height)) }, corner, photo)
}

pub fn shift(mark: &Mark, by: Place, photo: &Photo) -> Mark {
    let (width, height) = mark.size.unwrap_or_default();
    let x = whole(f64::from(mark.x) + by.0).clamp(0, photo.width - width);
    let y = whole(f64::from(mark.y) + by.1).clamp(0, photo.height - height);
    Mark { x, y, size: mark.size }
}

/// Upper left, upper right, lower right and lower left.
pub fn corners(mark: &Mark) -> Option<[Place; 4]> {
    let (width, height) = mark.size?;
    let (left, top) = (f64::from(mark.x), f64::from(mark.y));
    let (right, bottom) = (left + f64::from(width), top + f64::from(height));
    Some([(left, top), (right, top), (right, bottom), (left, bottom)])
}

pub fn middle(mark: &Mark) -> Place {
    let (width, height) = mark.size.unwrap_or_default();
    (f64::from(mark.x) + f64::from(width) / 2.0, f64::from(mark.y) + f64::from(height) / 2.0)
}

fn apart(a: Place, b: Place) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The nearest mark within reach. Inside several boxes, the one with the nearest middle.
pub fn find(marks: &[Mark], at: Place, reach: f64) -> Option<usize> {
    let distance = |mark: &Mark| {
        let (width, height) = mark.size.unwrap_or_default();
        let (left, top) = (f64::from(mark.x), f64::from(mark.y));
        let near = (at.0.clamp(left, left + f64::from(width)), at.1.clamp(top, top + f64::from(height)));
        apart(near, at)
    };
    let near = marks.iter().enumerate().map(|(i, mark)| (i, distance(mark), apart(middle(mark), at)));
    let near = near.filter(|(_, distance, _)| *distance <= reach);
    near.min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2))).map(|(i, ..)| i)
}

/// The corner under the pointer and the opposite one, which stays.
pub fn find_corner(mark: &Mark, at: Place, reach: f64) -> Option<Place> {
    let corners = corners(mark)?;
    let near = corners.iter().enumerate().map(|(i, corner)| (i, apart(*corner, at))).filter(|(_, d)| *d <= reach);
    near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| corners[(i + 2) % 4])
}

/// Each change is one step that can be undone.
#[derive(Clone, Default)]
pub struct Steps {
    pub marks: Vec<Mark>,
    past: Vec<Vec<Mark>>,
    future: Vec<Vec<Mark>>,
}

impl Steps {
    pub fn new(marks: Vec<Mark>) -> Self {
        Self { marks, ..Self::default() }
    }

    /// Answers whether something changed.
    pub fn change(&mut self, change: impl FnOnce(&mut Vec<Mark>)) -> bool {
        let before = self.marks.clone();
        change(&mut self.marks);
        if self.marks.len() > MAX_MARKS && self.marks.len() > before.len() {
            self.marks = before;
            return false;
        }
        if self.marks == before {
            return false;
        }
        self.past.push(before);
        if self.past.len() > STEPS {
            self.past.remove(0);
        }
        self.future.clear();
        true
    }

    pub fn undo(&mut self) {
        if let Some(before) = self.past.pop() {
            self.future.push(std::mem::replace(&mut self.marks, before));
        }
    }

    pub fn redo(&mut self) {
        if let Some(after) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.marks, after));
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn boxes(&self) -> usize {
        self.marks.iter().filter(|mark| mark.size.is_some()).count()
    }
}

/// How the photo is seen: pixels of the screen per pixel of the photo, and where its corner is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub scale: f64,
    pub x: f64,
    pub y: f64,
}

impl View {
    /// The whole photo, in the middle.
    pub fn whole(photo: &Photo, (width, height): Place) -> Self {
        let (w, h) = (f64::from(photo.width), f64::from(photo.height));
        let scale = (width / w).min(height / h).clamp(0.02, 16.0);
        Self { scale, x: (width - w * scale) / 2.0, y: (height - h * scale) / 2.0 }
    }

    pub fn to_photo(self, at: Place) -> Place {
        ((at.0 - self.x) / self.scale, (at.1 - self.y) / self.scale)
    }

    pub fn moved(self, by: Place) -> Self {
        Self { x: self.x + by.0, y: self.y + by.1, ..self }
    }

    /// The place under `anchor` does not move.
    pub fn zoomed(self, scale: f64, anchor: Place) -> Self {
        let scale = scale.clamp(0.02, 16.0);
        let (x, y) = self.to_photo(anchor);
        Self { scale, x: anchor.0 - x * scale, y: anchor.1 - y * scale }
    }

    pub fn centered(self, at: Place, size: Place) -> Self {
        Self { x: size.0 / 2.0 - at.0 * self.scale, y: size.1 / 2.0 - at.1 * self.scale, ..self }
    }

    /// Two fingers move, spread or close.
    pub fn pinched(self, before: (Place, Place), now: (Place, Place)) -> Self {
        let between = |(a, b): (Place, Place)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let (was, is) = (apart(before.0, before.1), apart(now.0, now.1));
        if was < 1.0 {
            return self;
        }
        let (from, to) = (between(before), between(now));
        self.zoomed(self.scale * is / was, from).moved((to.0 - from.0, to.1 - from.1))
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    const PHOTO: Photo = Photo { id: Uuid::nil(), width: 100, height: 50 };

    #[test]
    fn boxes_stay_inside_the_photo() {
        assert_eq!(frame((90.0, 40.0), (130.0, -5.0), &PHOTO), Mark { x: 90, y: 0, size: Some((10, 40)) });
        assert_eq!(frame((100.0, 50.0), (100.0, 50.0), &PHOTO).size, Some((1, 1)));
        assert_eq!(centered((1.0, 49.0), (12, 24), &PHOTO), Mark { x: 0, y: 26, size: Some((12, 24)) });
        for mark in [frame((-9.0, 80.0), (300.0, 9.0), &PHOTO), centered((0.0, 0.0), (500, 500), &PHOTO)] {
            assert!(mark.fits(100, 50), "{mark:?}");
        }
    }

    #[test]
    fn the_nearest_mark_answers() {
        let marks = [centered((20.0, 20.0), (10, 10), &PHOTO), point((27.0, 20.0), &PHOTO)];
        assert_eq!(find(&marks, (24.0, 20.0), 5.0), Some(0));
        assert_eq!(find(&marks, (26.8, 20.0), 5.0), Some(1));
        assert_eq!(find(&marks, (40.0, 20.0), 5.0), None);
        assert_eq!(find_corner(&marks[0], (14.0, 14.0), 3.0), Some((25.0, 25.0)));
        assert_eq!(find_corner(&marks[1], (27.0, 20.0), 3.0), None);
    }

    #[test]
    fn each_change_can_be_undone_and_done_again() {
        let mut steps = Steps::default();
        assert!(steps.change(|marks| marks.push(point((1.0, 1.0), &PHOTO))));
        assert!(!steps.change(|_| {}));
        steps.undo();
        assert!(steps.marks.is_empty() && steps.can_redo());
        steps.redo();
        assert_eq!(steps.marks.len(), 1);
        steps.undo();
        assert!(steps.change(|marks| marks.push(point((2.0, 2.0), &PHOTO))) && !steps.can_redo());
        let mut full = Steps::new(vec![point((0.0, 0.0), &PHOTO); MAX_MARKS]);
        assert!(!full.change(|marks| marks.push(point((1.0, 1.0), &PHOTO))));
    }

    #[test]
    fn zooming_keeps_the_place_under_the_pointer() {
        let view = View::whole(&PHOTO, (200.0, 200.0));
        assert_eq!(view, View { scale: 2.0, x: 0.0, y: 50.0 });
        let anchor = (30.0, 90.0);
        let near = view.zoomed(5.0, anchor);
        let (before, after) = (view.to_photo(anchor), near.to_photo(anchor));
        assert!(apart(before, after) < 1e-9);
        assert!((view.zoomed(99.0, anchor).scale - 16.0).abs() < 1e-9);
        let pinched = view.pinched(((0.0, 0.0), (10.0, 0.0)), ((5.0, 0.0), (25.0, 0.0)));
        assert!(
            (pinched.scale - 4.0).abs() < 1e-9
                && apart(pinched.to_photo((15.0, 0.0)), view.to_photo((5.0, 0.0))) < 1e-9
        );
    }
}
