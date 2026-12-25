use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};
use slint::{Image, SharedPixelBuffer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const HERO_BASE: [f32; 3] = [25.0, 25.0, 39.0];
const HERO_LEFT: f32 = 0.29;
const CARD: [f32; 3] = [25.0, 28.0, 41.0];
const ICON_SIZE: u32 = 256;
const FADE: [(f32, [f32; 4]); 5] = [
    (0.0, [18.0, 19.0, 29.0, 0.99]),
    (0.26, [21.0, 21.0, 34.0, 1.0]),
    (0.292, [21.0, 21.0, 34.0, 1.0]),
    (0.43, [27.0, 23.0, 34.0, 0.6]),
    (0.63, [22.0, 23.0, 34.0, 0.0]),
];

#[derive(Default)]
pub struct Art {
    small: HashMap<(PathBuf, u32, u32), Image>,
}

impl Art {
    pub fn forget(&mut self, file: &Path) {
        self.small.retain(|(path, _, _), _| path != file);
    }

    pub fn clear(&mut self) {
        self.small.clear();
    }

    pub fn rounded(&mut self, file: &Path, size: u32, radius: u32) -> Image {
        let key = (file.to_path_buf(), size, radius);
        if let Some(image) = self.small.get(&key) {
            return image.clone();
        }
        let Ok(source) = image::open(file) else {
            return Image::default();
        };
        let mut picture = cover(&source.to_rgba8(), size, size, 0.5, 0.5);
        round(&mut picture, radius as f32);
        let picture = finish(picture);
        self.small.insert(key, picture.clone());
        picture
    }
}

pub fn save_icon(from: &Path, to: &Path) -> bool {
    let Ok(source) = image::open(from) else {
        return false;
    };
    cover(&source.to_rgba8(), ICON_SIZE, ICON_SIZE, 0.5, 0.5).save(to).is_ok()
}

pub fn blurred(ui: &slint::Window) -> Image {
    let Ok(shot) = ui.take_snapshot() else {
        return Image::default();
    };
    let Some(full) = image::RgbaImage::from_raw(shot.width(), shot.height(), shot.as_bytes().to_vec()) else {
        return Image::default();
    };
    let small = image::imageops::thumbnail(&full, shot.width() / 2, shot.height() / 2);
    let small = image::imageops::fast_blur(&small, 2.0 * ui.scale_factor());
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(small.as_raw(), small.width(), small.height()))
}

pub fn hero(file: Option<&Path>, width: u32, height: u32, radius: f32, border: f32) -> Image {
    if width == 0 || height == 0 {
        return Image::default();
    }
    let left = (width as f32 * HERO_LEFT) as u32;
    let source = file.and_then(|file| image::open(file).ok());
    let picture = source.map(|source| cover(&source.to_rgba8(), width - left, height, 0.5, 0.4));

    let mut hero = RgbaImage::new(width, height);
    for (x, y, pixel) in hero.enumerate_pixels_mut() {
        let across = x as f32 / width as f32;
        let up = 1.0 - y as f32 / height as f32;
        let mut color = HERO_BASE;
        match &picture {
            Some(picture) if x >= left => {
                let under = picture.get_pixel(x - left, y).0;
                color = blend(color, [under[0] as f32, under[1] as f32, under[2] as f32, under[3] as f32 / 255.0]);
            }
            None => color = blend(color, [66.0, 78.0, 150.0, 0.75 * across * (1.0 - 0.5 * up)]),
            _ => {}
        }
        color = blend(color, [7.0, 10.0, 21.0, 0.27 * (1.0 - up / 0.45).max(0.0)]);
        color = blend(color, fade(across));

        let edge = inside(x as f32 + 0.5, y as f32 + 0.5, width as f32, height as f32, radius);
        let line = (1.0 - (edge - border + 0.5).clamp(0.0, 1.0)) * 0.09;
        color = blend(color, [255.0, 255.0, 255.0, line]);
        let alpha = (edge + 0.5).clamp(0.0, 1.0);
        *pixel = Rgba([color[0] as u8, color[1] as u8, color[2] as u8, (alpha * 255.0) as u8]);
    }
    finish(hero)
}

pub fn banner(file: Option<&Path>, width: u32, height: u32, radius: f32) -> Image {
    let source = file.and_then(|file| image::open(file).ok());
    let picture = source.map(|source| cover(&source.to_rgba8(), width, height, 0.5, 0.4));

    let mut banner = RgbaImage::new(width, height);
    for (x, y, pixel) in banner.enumerate_pixels_mut() {
        let across = x as f32 / width as f32;
        let down = y as f32 / height as f32;
        let mut color = match &picture {
            Some(picture) => {
                let under = picture.get_pixel(x, y).0;
                [under[0] as f32, under[1] as f32, under[2] as f32]
            }
            None => blend(CARD, [66.0, 78.0, 150.0, 0.3 + 0.4 * across]),
        };
        let shade = ((down - 0.3) / 0.6).clamp(0.0, 1.0);
        color = blend(color, [CARD[0], CARD[1], CARD[2], shade * shade * (3.0 - 2.0 * shade)]);

        let edge = inside(x as f32 + 0.5, y as f32 + 0.5, width as f32, height as f32 + radius, radius);
        let grain = (52.98 * (0.0671 * x as f32 + 0.00584 * y as f32).fract()).fract();
        let color = color.map(|part| (part + grain) as u8);
        *pixel = Rgba([color[0], color[1], color[2], ((edge + 0.5).clamp(0.0, 1.0) * 255.0) as u8]);
    }
    finish(banner)
}

fn cover(source: &RgbaImage, width: u32, height: u32, across: f32, down: f32) -> RgbaImage {
    let scale = (width as f32 / source.width() as f32).max(height as f32 / source.height() as f32);
    let crop_width = ((width as f32 / scale).round() as u32).clamp(1, source.width());
    let crop_height = ((height as f32 / scale).round() as u32).clamp(1, source.height());
    let x = ((source.width() - crop_width) as f32 * across) as u32;
    let y = ((source.height() - crop_height) as f32 * down) as u32;
    let crop = imageops::crop_imm(source, x, y, crop_width, crop_height).to_image();
    imageops::resize(&crop, width, height, FilterType::Lanczos3)
}

fn round(picture: &mut RgbaImage, radius: f32) {
    let (width, height) = (picture.width() as f32, picture.height() as f32);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let edge = inside(x as f32 + 0.5, y as f32 + 0.5, width, height, radius);
        pixel[3] = (pixel[3] as f32 * (edge + 0.5).clamp(0.0, 1.0)) as u8;
    }
}

fn inside(x: f32, y: f32, width: f32, height: f32, radius: f32) -> f32 {
    let across = (x - width / 2.0).abs() - width / 2.0 + radius;
    let down = (y - height / 2.0).abs() - height / 2.0 + radius;
    let outer = across.max(0.0).hypot(down.max(0.0)) + across.max(down).min(0.0);
    radius - outer
}

fn fade(across: f32) -> [f32; 4] {
    let mut before = FADE[0];
    for stop in FADE {
        if across < stop.0 {
            let amount = (across - before.0) / (stop.0 - before.0);
            return std::array::from_fn(|index| before.1[index] + (stop.1[index] - before.1[index]) * amount);
        }
        before = stop;
    }
    before.1
}

fn blend(under: [f32; 3], over: [f32; 4]) -> [f32; 3] {
    std::array::from_fn(|index| under[index] + (over[index] - under[index]) * over[3])
}

fn finish(picture: RgbaImage) -> Image {
    let (width, height) = picture.dimensions();
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(picture.as_raw(), width, height))
}
