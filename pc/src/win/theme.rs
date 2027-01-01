//! Colore principale e sfondo del desktop, per dare alla dashboard l'aspetto di Windows.

use super::Wake;
use crate::log;
use base64::Engine;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STREAM_SEEK_END, STREAM_SEEK_SET};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper, SHCreateMemStream};
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETDESKWALLPAPER, SystemParametersInfoW};
use windows::core::{Error, HSTRING, PWSTR, Result};

const POLL: Duration = Duration::from_secs(2);
/// Più o meno i punti dello schermo di un telefono.
const WIDTH: u32 = 1920;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Theme {
    /// Come `#D98C5A`.
    pub accent: Option<String>,
    /// JPEG in base64.
    pub wallpaper: Option<Arc<str>>,
}

pub type SharedTheme = Arc<Mutex<Theme>>;

pub fn start(wake: Arc<Wake>) -> SharedTheme {
    let shared = SharedTheme::default();
    let theme = shared.clone();
    std::thread::Builder::new()
        .name("aspetto".into())
        .spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut current = None;
            loop {
                let source = wallpaper_sources();
                let mut new = theme.lock().unwrap().clone();
                new.accent = accent().ok();
                if current.as_ref() != Some(&source) {
                    new.wallpaper = source.iter().find_map(|(path, _)| match read(path) {
                        Ok(png) => {
                            log!("sfondo del desktop letto");
                            Some(base64::engine::general_purpose::STANDARD.encode(png).into())
                        }
                        Err(e) => {
                            log!("sfondo del desktop non leggibile: {e}");
                            None
                        }
                    });
                    if source.is_empty() {
                        log!("il desktop non ha un'immagine di sfondo");
                    }
                    current = Some(source);
                }
                let changed = {
                    let mut theme = theme.lock().unwrap();
                    let changed = *theme != new;
                    *theme = new;
                    changed
                };
                if changed {
                    wake.wake();
                }
                std::thread::sleep(POLL);
            }
        })
        .expect("avvio del thread dell'aspetto");
    shared
}

fn accent() -> Result<String> {
    let color = UISettings::new()?.GetColorValue(UIColorType::Accent)?;
    Ok(format!("#{:02X}{:02X}{:02X}", color.R, color.G, color.B))
}

/// I file da cui ricavare lo sfondo, dal più affidabile, e quando sono cambiati.
/// Nessuno con un colore a tinta unita.
fn wallpaper_sources() -> Vec<(PathBuf, SystemTime)> {
    let mut paths = monitor_wallpapers().unwrap_or_default();
    let mut buffer = [0u16; 520];
    let size = buffer.len() as u32;
    let data = Some(buffer.as_mut_ptr().cast());
    if unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, size, data, Default::default()) }.is_ok() {
        let length = buffer.iter().position(|&c| c == 0).unwrap_or(0);
        paths.push(String::from_utf16_lossy(&buffer[..length]));
    }
    paths.retain(|p| !p.is_empty());
    let mut paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    if !paths.is_empty()
        && let Some(data) = std::env::var_os("APPDATA")
    {
        // Le copie di Windows servono se l'originale è stato spostato o ha un formato insolito.
        let copies = Path::new(&data).join(r"Microsoft\Windows\Themes");
        paths.extend(["TranscodedWallpaper", "Transcoded_000"].map(|name| copies.join(name)));
    }
    paths
        .into_iter()
        .filter_map(|path| {
            let modified = path.metadata().ok()?.modified().ok()?;
            Some((path, modified))
        })
        .collect()
}

/// Con più schermi ognuno può avere il suo: si comincia dal primo.
fn monitor_wallpapers() -> Result<Vec<String>> {
    unsafe {
        let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
        let text = |text: PWSTR| {
            let result = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0.cast()));
            result
        };
        let mut list = Vec::new();
        for i in 0..desktop.GetMonitorDevicePathCount()? {
            // Gli schermi scollegati danno errore.
            let path = desktop.GetMonitorDevicePathAt(i).map(text).and_then(|monitor| desktop.GetWallpaper(&HSTRING::from(monitor)));
            list.extend(path.map(text));
        }
        Ok(list)
    }
}

/// Lo sfondo in JPEG, rimpicciolito solo se è più grande di quanto serva al telefono.
fn read(path: &Path) -> Result<Vec<u8>> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL)?;
        let path = HSTRING::from(path);
        let decoder = factory.CreateDecoderFromFilename(&path, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        let new_width = width.clamp(1, WIDTH);
        let new_height = (u64::from(height) * u64::from(new_width) / u64::from(width.max(1))).clamp(1, 2 * u64::from(WIDTH)) as u32;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&frame, new_width, new_height, WICBitmapInterpolationModeFant)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(&scaler, &format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;

        let stream = SHCreateMemStream(None).ok_or_else(Error::empty)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut output = None;
        encoder.CreateNewFrame(&mut output, std::ptr::null_mut())?;
        let output = output.ok_or_else(Error::empty)?;
        output.Initialize(None)?;
        output.SetSize(new_width, new_height)?;
        output.SetPixelFormat(&mut format)?;
        output.WriteSource(&converter, std::ptr::null())?;
        output.Commit()?;
        encoder.Commit()?;

        let mut size = 0;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = vec![0u8; size as usize];
        let mut read = 0;
        stream.Read(bytes.as_mut_ptr().cast(), size as u32, Some(&mut read)).ok()?;
        bytes.truncate(read as usize);
        Ok(bytes)
    }
}
