use crate::api::private_write;
use image::{ImageReader, Limits};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use tokio::sync::Mutex;

const MAX_WALLPAPER_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_ALLOCATION: u64 = 96 * 1024 * 1024;
const MAX_IMAGE_DIMENSION: u32 = 4_096;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub accent: String,
    pub background: String,
    pub surface: String,
    pub text: String,
}

pub fn presets() -> Vec<Theme> {
    [
        (
            "violet", "neisora", "#d5c6ff", "#0c0d10", "#141318", "#f4f3f6",
        ),
        (
            "ocean",
            "Прилив",
            "#8cced8",
            "#0a1014",
            "#111c22",
            "#eef7f8",
        ),
        ("forest", "Мох", "#b0d19b", "#0c110e", "#172018", "#f0f5ed"),
        (
            "rose",
            "Розовый кварц",
            "#e5b1be",
            "#140e12",
            "#23171e",
            "#faf0f4",
        ),
        ("amber", "Закат", "#e5be87", "#13100b", "#221b13", "#faf4ea"),
        ("mono", "Графит", "#d4d6db", "#0e1012", "#1a1d21", "#f2f3f5"),
    ]
    .into_iter()
    .map(|(id, name, accent, background, surface, text)| Theme {
        id: id.into(),
        name: name.into(),
        accent: accent.into(),
        background: background.into(),
        surface: surface.into(),
        text: text.into(),
    })
    .collect()
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualizerPreferences {
    pub mode: String,
    pub sensitivity: f64,
    pub intensity: f64,
    pub speed: f64,
}
impl Default for VisualizerPreferences {
    fn default() -> Self {
        Self {
            mode: "ribbon".into(),
            sensitivity: 0.45,
            intensity: 0.55,
            speed: 1.0,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub interface_style: String,
    pub selected: String,
    pub custom: Vec<Theme>,
    pub follow_wallpaper: bool,
    pub visualizer: VisualizerPreferences,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            interface_style: "classic".into(),
            selected: "violet".into(),
            custom: vec![],
            follow_wallpaper: false,
            visualizer: VisualizerPreferences::default(),
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceState {
    pub preferences: Preferences,
    pub wallpaper: Option<Theme>,
}
pub struct Appearance {
    directory: PathBuf,
    pub preferences: Mutex<Preferences>,
    wallpaper: Mutex<Option<(String, Theme)>>,
}
fn valid_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_preferences(p: &Preferences) -> bool {
    ["classic", "frosted"].contains(&p.interface_style.as_str())
        && ["off", "ribbon", "rings", "waves", "orbit", "dunes"].contains(&p.visualizer.mode.as_str())
        && (0.0..=1.0).contains(&p.visualizer.sensitivity)
        && p.visualizer.intensity.is_finite()
        && (0.0..=1.0).contains(&p.visualizer.intensity)
        && p.visualizer.speed.is_finite()
        && (0.5..=2.0).contains(&p.visualizer.speed)
        && p.selected.len() <= 100
        && p.custom.len() <= 40
        && p.custom.iter().all(|t| {
            t.name.len() <= 100
                && t.id.len() <= 100
                && [&t.accent, &t.background, &t.surface, &t.text]
                    .iter()
                    .all(|s| valid_color(s))
        })
}
impl Appearance {
    pub fn new(directory: PathBuf) -> Self {
        let prefs = std::fs::read(directory.join("appearance.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .filter(valid_preferences)
            .unwrap_or_default();
        Self {
            directory,
            preferences: Mutex::new(prefs),
            wallpaper: Mutex::new(None),
        }
    }
    pub async fn save(&self, preferences: Preferences) -> Result<(), String> {
        if !valid_preferences(&preferences) {
            return Err("Проверь название и цвета темы".into());
        }
        let mut current = self.preferences.lock().await;
        private_write(
            &self.directory.join("appearance.json"),
            &serde_json::to_vec(&preferences).map_err(|e| e.to_string())?,
        )?;
        *current = preferences;
        Ok(())
    }
    pub async fn state(&self) -> AppearanceState {
        let preferences = self.preferences.lock().await.clone();
        AppearanceState {
            preferences,
            wallpaper: None,
        }
    }
    pub async fn wallpaper_theme(&self, path: PathBuf) -> Result<Theme, String> {
        let path = std::fs::canonicalize(path).map_err(|_| "Файл обоев недоступен")?;
        if !path.is_file() {
            return Err("Обои должны быть локальным изображением".into());
        }
        let extension = path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let common_raster = matches!(
            extension.as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp"
        );
        if !(common_raster || cfg!(feature = "native-avif") && extension == "avif") {
            return Err("Этот формат обоев пока не поддерживается".into());
        }
        let modified = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|t| t.as_nanos())
            .unwrap_or_default();
        let key = format!("{}:{modified}", path.display());
        if let Some(theme) = self
            .wallpaper
            .lock()
            .await
            .as_ref()
            .filter(|(old, _)| old == &key)
            .map(|(_, theme)| theme.clone())
        {
            return Ok(theme);
        }
        let sample_path = path.clone();
        let rgb = tokio::task::spawn_blocking(move || dominant_color(&sample_path))
            .await
            .map_err(|_| "Не удалось обработать изображение обоев")??;
        let theme = theme_from_color(rgb);
        *self.wallpaper.lock().await = Some((key, theme.clone()));
        Ok(theme)
    }
}

pub fn theme_from_color(rgb: [u8; 3]) -> Theme {
    Theme {
        id: "wallpaper".into(),
        name: "Из обоев".into(),
        accent: color(rgb, 0.35, 0.65),
        background: color(rgb, 0.0, 0.065),
        surface: color(rgb, 0.025, 0.085),
        text: "#f3f2f5".into(),
    }
}

fn dominant_color(path: &Path) -> Result<[u8; 3], String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| "Не удалось открыть файл обоев")?
        .take(MAX_WALLPAPER_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Не удалось прочитать файл обоев")?;
    if bytes.len() as u64 > MAX_WALLPAPER_BYTES {
        return Err("Файл обоев слишком большой".into());
    }

    let dimensions = ImageReader::new(std::io::Cursor::new(bytes.as_slice()))
        .with_guessed_format()
        .map_err(|_| "Не удалось определить формат обоев")?
        .into_dimensions()
        .map_err(|_| "Не удалось прочитать размеры обоев")?;
    if dimensions.0 == 0
        || dimensions.1 == 0
        || dimensions.0 > MAX_IMAGE_DIMENSION
        || dimensions.1 > MAX_IMAGE_DIMENSION
    {
        return Err("Разрешение обоев превышает допустимое".into());
    }

    let mut reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "Не удалось определить формат обоев")?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_ALLOCATION);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|_| "Не удалось декодировать изображение обоев")?
        .thumbnail_exact(64, 64)
        .to_rgb8();

    let mut histogram = HashMap::<u16, (u32, [u64; 3])>::new();
    for pixel in image.pixels() {
        let [r, g, b] = pixel.0;
        let bucket = ((r as u16 >> 3) << 10) | ((g as u16 >> 3) << 5) | (b as u16 >> 3);
        let entry = histogram.entry(bucket).or_insert((0, [0; 3]));
        entry.0 += 1;
        entry.1[0] += r as u64;
        entry.1[1] += g as u64;
        entry.1[2] += b as u64;
    }

    let mut best: Option<(f64, [u8; 3])> = None;
    for (count, sums) in histogram.into_values() {
        let rgb = sums.map(|sum| (sum / count as u64) as u8);
        let hi = rgb[0].max(rgb[1]).max(rgb[2]) as f64;
        let lo = rgb[0].min(rgb[1]).min(rgb[2]) as f64;
        if hi < 45.0 || lo > 235.0 {
            continue;
        }
        let score = (count as f64).sqrt() * ((hi - lo) / 255.0 + 0.1);
        if best.as_ref().is_none_or(|(old, _)| score > *old) {
            best = Some((score, rgb));
        }
    }
    Ok(best.map(|(_, rgb)| rgb).unwrap_or([180, 180, 190]))
}
fn color(rgb: [u8; 3], white: f64, amount: f64) -> String {
    let c = rgb.map(|x| ((x as f64 * amount + 255.0 * white).clamp(0.0, 255.0)) as u8);
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn built_in_palette_ids_and_colors_are_valid_and_unique() {
        let palettes = presets();
        let ids: std::collections::HashSet<_> = palettes.iter().map(|theme| &theme.id).collect();
        assert_eq!(palettes.len(), 6);
        assert_eq!(ids.len(), palettes.len());
        assert!(palettes.iter().all(|theme| {
            [
                &theme.accent,
                &theme.background,
                &theme.surface,
                &theme.text,
            ]
            .iter()
            .all(|color| valid_color(color))
        }));
    }

    #[test]
    fn old_palettes_keep_classic_and_interface_style_is_validated() {
        let mut old = serde_json::to_value(Preferences::default()).unwrap();
        old.as_object_mut().unwrap().remove("interfaceStyle");
        old["selected"] = serde_json::json!("ocean");
        let mut loaded: Preferences = serde_json::from_value(old).unwrap();
        assert_eq!(loaded.interface_style, "classic");
        assert_eq!(loaded.selected, "ocean");
        loaded.interface_style = "frosted".into();
        assert!(valid_preferences(&loaded));
        let reloaded: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&loaded).unwrap()).unwrap();
        assert_eq!(reloaded.interface_style, "frosted");
        assert_eq!(reloaded.selected, "ocean");
        loaded.interface_style = "unknown".into();
        assert!(!valid_preferences(&loaded));
    }
    #[tokio::test]
    async fn wallpaper_colors_are_sampled_in_process_from_a_bounded_local_image() {
        let dir = std::env::temp_dir().join(format!(
            "neisora-wallpaper-native-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let image_path = dir.join("sample.png");
        let mut image = image::RgbImage::from_pixel(64, 64, image::Rgb([255, 255, 255]));
        for y in 0..64 {
            for x in 0..32 {
                image.put_pixel(x, y, image::Rgb([120, 40, 210]));
            }
        }
        image.save(&image_path).unwrap();
        let appearance = Appearance::new(dir.clone());
        let theme = appearance.wallpaper_theme(image_path).await.unwrap();
        assert_eq!(theme.id, "wallpaper");
        assert_ne!(theme.accent, "#ffffff");
        assert_eq!(
            appearance
                .wallpaper
                .lock()
                .await
                .as_ref()
                .map(|(_, cached)| cached.accent.clone()),
            Some(theme.accent)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(feature = "native-avif")]
    #[tokio::test]
    async fn avif_wallpaper_is_decoded_in_process_with_existing_bounds() {
        let dir = std::env::temp_dir().join(format!(
            "neisora-avif-wallpaper-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/synthetic-wallpaper.avif");
        let appearance = Appearance::new(dir.clone());
        let theme = appearance.wallpaper_theme(path).await.unwrap();
        assert_eq!(theme.id, "wallpaper");
        assert_ne!(theme.accent, color([180, 180, 190], 0.35, 0.65));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn wallpaper_decoder_rejects_dimensions_over_the_limit() {
        let dir = std::env::temp_dir().join(format!(
            "neisora-wallpaper-limits-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let image_path = dir.join("oversized.png");
        image::RgbImage::from_pixel(MAX_IMAGE_DIMENSION + 1, 1, image::Rgb([80, 40, 120]))
            .save(&image_path)
            .unwrap();
        assert!(dominant_color(&image_path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn persisted_invalid_theme_falls_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("neisora-theme-audit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = Preferences::default();
        p.visualizer.speed = 999.0;
        std::fs::write(dir.join("appearance.json"), serde_json::to_vec(&p).unwrap()).unwrap();
        let loaded = Appearance::new(dir.clone());
        assert_eq!(loaded.preferences.try_lock().unwrap().visualizer.speed, 1.0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn saving_a_palette_persists_selection_and_other_preferences() {
        let dir = std::env::temp_dir().join(format!(
            "neisora-theme-save-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let appearance = Appearance::new(dir.clone());
        let preferences = Preferences {
            selected: "ocean".into(),
            visualizer: VisualizerPreferences {
                speed: 1.4,
                ..VisualizerPreferences::default()
            },
            ..Preferences::default()
        };
        appearance.save(preferences).await.unwrap();

        let restored = Appearance::new(dir.clone());
        let restored = restored.preferences.lock().await.clone();
        assert_eq!(restored.selected, "ocean");
        assert_eq!(restored.visualizer.speed, 1.4);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn custom_palettes_persist_and_invalid_or_excess_palettes_are_rejected() {
        let dir = std::env::temp_dir().join(format!(
            "neisora-custom-theme-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let appearance = Appearance::new(dir.clone());
        let custom = Theme {
            id: "custom-test".into(),
            name: "Test palette".into(),
            accent: "#123456".into(),
            background: "#010203".into(),
            surface: "#111213".into(),
            text: "#fefefe".into(),
        };
        let mut preferences = Preferences {
            selected: custom.id.clone(),
            custom: vec![custom.clone()],
            ..Preferences::default()
        };
        appearance.save(preferences.clone()).await.unwrap();
        let restored = Appearance::new(dir.clone())
            .preferences
            .lock()
            .await
            .clone();
        assert_eq!(restored.selected, custom.id);
        assert_eq!(restored.custom[0].accent, "#123456");

        preferences.custom[0].accent = "not-a-color".into();
        assert!(appearance.save(preferences.clone()).await.is_err());
        preferences.custom[0].accent = "#123456".into();
        preferences.custom = (0..41)
            .map(|index| Theme {
                id: format!("custom-{index}"),
                ..custom.clone()
            })
            .collect();
        assert!(appearance.save(preferences).await.is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
