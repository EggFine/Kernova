//! What was drawn, kept to draw it again: later, elsewhere, or on another
//! thread than the one that knows what to draw.

use crate::affine::Affine;
use crate::canvas::{Bitmap, Canvas, Font, Paint, Stroke};
use crate::color::Rgba;
use crate::path::{Path, Rect};
use std::sync::Arc;

/// A picture that is read only once it is drawn.
pub trait LatePicture: Send + Sync {
    fn read(&self) -> Option<Arc<Bitmap>>;
}

/// A canvas that keeps what is drawn on it.
pub struct Recording {
    /// From the coordinates of each transform and clip in force to the
    /// dots it will be drawn with, as far as the recording knows.
    places: Vec<Affine>,
    steps: Vec<Step>,
}

enum Step {
    Transform(Affine),
    Clip(Path),
    Pop,
    Fill(Path, Paint),
    Letters(Path, Paint),
    Stroke(Path, Stroke, Paint),
    Bitmap(Arc<Bitmap>, Rect),
    Late(Arc<dyn LatePicture>, Rect),
    Text(String, Font, Rgba, (f32, f32)),
}

impl Recording {
    /// For drawing on a canvas that has `density` dots to a point.
    pub fn new(density: f32) -> Self {
        Recording {
            places: vec![Affine::scale(density, density)],
            steps: Vec::new(),
        }
    }

    /// From the present coordinates to the dots it will be drawn with.
    pub fn place(&self) -> Affine {
        self.places.last().copied().unwrap_or_default()
    }

    /// Draws a picture stretched over a rectangle, read when the recording
    /// is drawn.
    pub fn late_picture(&mut self, picture: Arc<dyn LatePicture>, at: Rect) {
        self.steps.push(Step::Late(picture, at));
    }

    /// Draws it all on another canvas.
    pub fn draw(&self, canvas: &mut dyn Canvas) {
        for step in &self.steps {
            match step {
                Step::Transform(transform) => canvas.push_transform(*transform),
                Step::Clip(path) => canvas.push_clip(path),
                Step::Pop => canvas.pop(),
                Step::Fill(path, paint) => canvas.fill(path, paint),
                Step::Letters(path, paint) => canvas.letters(path, paint),
                Step::Stroke(path, stroke, paint) => canvas.stroke(path, stroke, paint),
                Step::Bitmap(bitmap, at) => canvas.bitmap(bitmap, *at),
                Step::Late(picture, at) => {
                    if let Some(bitmap) = picture.read() {
                        canvas.bitmap(&bitmap, *at);
                    }
                }
                Step::Text(text, font, color, at) => canvas.text(text, font, *color, at.0, at.1),
            }
        }
    }
}

impl Canvas for Recording {
    fn density(&self) -> f32 {
        self.place().uniform_scale()
    }

    fn push_transform(&mut self, transform: Affine) {
        self.places.push(self.place().then(transform));
        self.steps.push(Step::Transform(transform));
    }

    fn push_clip(&mut self, path: &Path) {
        self.places.push(self.place());
        self.steps.push(Step::Clip(path.clone()));
    }

    fn pop(&mut self) {
        if self.places.len() > 1 {
            self.places.pop();
            self.steps.push(Step::Pop);
        }
    }

    fn fill(&mut self, path: &Path, paint: &Paint) {
        self.steps.push(Step::Fill(path.clone(), paint.clone()));
    }

    fn letters(&mut self, outlines: &Path, paint: &Paint) {
        self.steps
            .push(Step::Letters(outlines.clone(), paint.clone()));
    }

    fn stroke(&mut self, path: &Path, stroke: &Stroke, paint: &Paint) {
        self.steps
            .push(Step::Stroke(path.clone(), stroke.clone(), paint.clone()));
    }

    fn bitmap(&mut self, bitmap: &Arc<Bitmap>, at: Rect) {
        self.steps.push(Step::Bitmap(bitmap.clone(), at));
    }

    fn text(&mut self, text: &str, font: &Font, color: Rgba, x: f32, y: f32) {
        self.steps
            .push(Step::Text(text.to_owned(), font.clone(), color, (x, y)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::RasterCanvas;

    fn scene(canvas: &mut dyn Canvas) {
        canvas.push_transform(Affine::rotate(10.0));
        canvas.push_clip(&Path::ellipse(20.0, 14.0, 15.0, 12.0));
        let red = Paint::Solid(Rgba::rgb(200, 30, 30));
        canvas.fill(&Path::rect(Rect::new(4.0, 4.0, 30.0, 20.0)), &red);
        canvas.pop();
        let line = Path::polyline(&[(2.0, 30.0), (30.0, 6.0)]);
        canvas.stroke(&line, &Stroke::new(3.0), &Rgba::BLACK.into());
        canvas.pop();
    }

    #[test]
    fn a_recording_draws_what_was_drawn() {
        let blank = || RasterCanvas::new(40, 40, Affine::translate(0.0, 0.0)).unwrap();
        let mut direct = blank();
        scene(&mut direct);
        let mut recording = Recording::new(1.0);
        scene(&mut recording);
        // On another thread, as it is meant for.
        let again = std::thread::spawn(move || {
            let mut canvas = RasterCanvas::new(40, 40, Affine::translate(0.0, 0.0)).unwrap();
            recording.draw(&mut canvas);
            canvas.finish().unwrap()
        });
        let (direct, again) = (direct.finish().unwrap(), again.join().unwrap());
        assert!(direct.dots().iter().any(|dot| *dot > 0));
        assert_eq!(direct.dots(), again.dots());
    }

    #[test]
    fn a_recording_knows_how_fine_it_will_be_drawn() {
        let mut recording = Recording::new(2.0);
        recording.push_transform(Affine::scale(3.0, 3.0));
        assert_eq!(recording.density(), 6.0);
        recording.pop();
        recording.pop();
        assert_eq!(recording.density(), 2.0);
    }
}
