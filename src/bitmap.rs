use crate::settings::Language;
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::ErrorKind,
    mem::{forget, size_of},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{copy_nonoverlapping, null, null_mut},
    slice,
    sync::atomic::{AtomicU64, Ordering},
};

use windows::{
    Win32::{
        Foundation::{
            E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, ERROR_CANCELLED, GENERIC_WRITE, HANDLE, HGLOBAL,
            HWND, RPC_E_CHANGED_MODE,
        },
        Graphics::{
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
                CreateDIBSection, DIB_RGB_COLORS, DeleteDC, GdiFlush, GetDC, HDC, ReleaseDC,
                SRCCOPY, SelectObject,
            },
            Imaging::{
                CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
                IWICImagingFactory, WICBitmapEncoderNoCache,
            },
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGC_DEFAULT,
            },
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_DIB,
            SystemInformation::GetLocalTime,
        },
        UI::{
            Shell::{
                Common::COMDLG_FILTERSPEC, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
                FOS_NOTESTFILECREATE, FOS_OVERWRITEPROMPT, FOS_STRICTFILETYPES, FileSaveDialog,
                IFileSaveDialog, SIGDN_FILESYSPATH,
            },
            WindowsAndMessaging::{
                GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
                SM_YVIRTUALSCREEN,
            },
        },
    },
    core::{Error, HSTRING, Owned, PCWSTR, Result, w},
};

#[derive(Default)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Bitmap {
    pub fn capture() -> Result<(Self, i32, i32)> {
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if width <= 0 || height <= 0 {
                return Err(E_FAIL.into());
            }
            let size = pixel_len(width as u32, height as u32)?;
            let mut pixels = Vec::new();
            pixels.try_reserve_exact(size).map_err(|_| E_OUTOFMEMORY)?;

            let desktop = DesktopDc(GetDC(None));
            if desktop.0.is_invalid() {
                return Err(E_FAIL.into());
            }
            let info = BITMAPINFO {
                bmiHeader: dib_header(width, -height),
                ..BITMAPINFO::default()
            };
            let mut bits = null_mut();
            let bitmap = Owned::new(CreateDIBSection(
                Some(desktop.0),
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                None,
                0,
            )?);
            if bits.is_null() {
                return Err(E_FAIL.into());
            }
            bits.cast::<u8>().write_bytes(0, size);
            let memory = MemoryDc(CreateCompatibleDC(Some(desktop.0)));
            if memory.0.is_invalid() {
                return Err(E_FAIL.into());
            }
            let previous = SelectObject(memory.0, (*bitmap).into());
            if previous.is_invalid() {
                return Err(E_FAIL.into());
            }
            let copied = BitBlt(
                memory.0,
                0,
                0,
                width,
                height,
                Some(desktop.0),
                x,
                y,
                SRCCOPY | CAPTUREBLT,
            );
            let flushed = GdiFlush();
            SelectObject(memory.0, previous);
            copied?;
            if !flushed.as_bool() {
                return Err(E_FAIL.into());
            }

            pixels.extend_from_slice(slice::from_raw_parts(bits.cast::<u8>(), size));
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
            Ok((
                Self {
                    width: width as u32,
                    height: height as u32,
                    pixels,
                },
                x,
                y,
            ))
        }
    }

    pub fn crop(&self, left: u32, top: u32, width: u32, height: u32) -> Self {
        let stride = self.width as usize * 4;
        let left = left as usize * 4;
        let row_size = width as usize * 4;
        let mut pixels = Vec::with_capacity(row_size * height as usize);
        for row in self
            .pixels
            .chunks_exact(stride)
            .skip(top as usize)
            .take(height as usize)
        {
            pixels.extend_from_slice(&row[left..left + row_size]);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    // Average a bounded number of samples so thin strokes survive the reduction.
    pub fn thumbnail(&self) -> Self {
        self.thumbnail_within(160, 160)
    }

    pub fn thumbnail_within(&self, max_width: u32, max_height: u32) -> Self {
        let step = self
            .width
            .div_ceil(max_width)
            .max(self.height.div_ceil(max_height))
            .max(1);
        let width = self.width.div_ceil(step);
        let height = self.height.div_ceil(step);
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        let stride = self.width as usize;
        let source = self.pixels.as_chunks::<4>().0;
        let sample = step.div_ceil(4) as usize;
        for y in (0..self.height).step_by(step as usize) {
            for x in (0..self.width).step_by(step as usize) {
                let mut sum = [0u16; 3];
                let mut count = 0;
                for row in (y..(y + step).min(self.height)).step_by(sample) {
                    for col in (x..(x + step).min(self.width)).step_by(sample) {
                        let p = source[row as usize * stride + col as usize];
                        for c in 0..3 {
                            sum[c] += u16::from(p[c]);
                        }
                        count += 1;
                    }
                }
                pixels.extend_from_slice(&sum.map(|v| (v / count) as u8));
                pixels.push(255);
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    fn clipboard_data(&self) -> Result<Owned<HGLOBAL>> {
        self.validate()?;
        unsafe {
            let header = dib_header(self.width as i32, self.height as i32);
            let header_size = size_of::<BITMAPINFOHEADER>();
            let memory = Owned::new(GlobalAlloc(GMEM_MOVEABLE, header_size + self.pixels.len())?);
            let buffer = GlobalLock(*memory).cast::<u8>();
            if buffer.is_null() {
                return Err(Error::from_thread());
            }
            buffer.cast::<BITMAPINFOHEADER>().write(header);
            let row_size = self.width as usize * 4;
            for (index, row) in self.pixels.chunks_exact(row_size).rev().enumerate() {
                copy_nonoverlapping(
                    row.as_ptr(),
                    buffer.add(header_size + index * row_size),
                    row_size,
                );
            }
            // The final successful unlock returns FALSE with a zero error code.
            if let Err(error) = GlobalUnlock(*memory) {
                error.code().ok()?;
            }

            Ok(memory)
        }
    }

    pub fn copy(&self, owner: HWND) -> Result<()> {
        let memory = self.clipboard_data()?;
        unsafe {
            OpenClipboard(Some(owner))?;
            let published = EmptyClipboard()
                .and_then(|()| SetClipboardData(u32::from(CF_DIB.0), Some(HANDLE((*memory).0))));
            if published.is_ok() {
                forget(memory);
            }
            let closed = CloseClipboard();
            published.and(closed)
        }
    }

    pub fn save_as(&self, owner: HWND, lang: Language) -> Result<bool> {
        let _apartment = Apartment::enter()?;
        let path = unsafe {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            let options = dialog.GetOptions()?
                | FOS_FORCEFILESYSTEM
                | FOS_NOCHANGEDIR
                | FOS_NOTESTFILECREATE
                | FOS_OVERWRITEPROMPT
                | FOS_STRICTFILETYPES;
            dialog.SetOptions(options)?;
            dialog.SetTitle(&HSTRING::from(lang.t("Save PNG Image", "PNG 이미지 저장")))?;
            let filter = HSTRING::from(lang.t("PNG Image (*.png)", "PNG 이미지 (*.png)"));
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: PCWSTR(filter.as_ptr()),
                pszSpec: w!("*.png"),
            }])?;
            dialog.SetDefaultExtension(w!("png"))?;
            let now = GetLocalTime();
            let name = HSTRING::from(format!(
                "RCapture-{:04}{:02}{:02}-{:02}{:02}{:02}.png",
                now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond,
            ));
            dialog.SetFileName(&name)?;
            match dialog.Show(Some(owner)) {
                Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return Ok(false),
                result => result?,
            }
            let raw = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = OsString::from_wide(raw.as_wide());
            CoTaskMemFree(Some(raw.0.cast()));
            PathBuf::from(path)
        };

        self.save_png(&path)?;
        Ok(true)
    }

    pub fn save_png(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let path = std::path::absolute(path)?;
        let temporary = reserve_temp_file(&path)?;
        let result = self
            .encode_png(&temporary)
            .and_then(|()| fs::rename(&temporary, &path).map_err(Error::from));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    fn encode_png(&self, path: &Path) -> Result<()> {
        let _apartment = match Apartment::enter() {
            Ok(apartment) => Some(apartment),
            Err(error) if error.code() == RPC_E_CHANGED_MODE => None,
            Err(error) => return Err(error),
        };
        let path = fs::canonicalize(path)?;
        let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromFilename(PCWSTR(path.as_ptr()), GENERIC_WRITE.0)?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            let mut options = None;
            encoder.CreateNewFrame(&mut frame, &mut options)?;
            let frame = frame.ok_or(E_FAIL)?;
            frame.Initialize(options.as_ref())?;
            frame.SetSize(self.width, self.height)?;
            let mut format = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut format)?;
            if format != GUID_WICPixelFormat32bppBGRA {
                return Err(E_FAIL.into());
            }
            frame.WritePixels(self.height, self.width * 4, &self.pixels)?;
            frame.Commit()?;
            encoder.Commit()?;
            stream.Commit(STGC_DEFAULT)
        }
    }

    fn validate(&self) -> Result<()> {
        if self.pixels.len() != pixel_len(self.width, self.height)? {
            return Err(E_INVALIDARG.into());
        }
        Ok(())
    }
}

fn pixel_len(width: u32, height: u32) -> Result<usize> {
    width
        .checked_mul(4)
        .and_then(|stride| stride.checked_mul(height))
        .map(|size| size as usize)
        .filter(|&size| size > 0 && size <= isize::MAX as usize - size_of::<BITMAPINFOHEADER>())
        .ok_or_else(|| E_INVALIDARG.into())
}

fn dib_header(width: i32, height: i32) -> BITMAPINFOHEADER {
    BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..BITMAPINFOHEADER::default()
    }
}

fn reserve_temp_file(path: &Path) -> Result<PathBuf> {
    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
    loop {
        let id = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        let name = format!(".RCapture-{}-{id}.tmp", std::process::id());
        if path
            .file_name()
            .is_some_and(|target| target.eq_ignore_ascii_case(OsStr::new(&name)))
        {
            continue;
        }
        let temporary = path.with_file_name(name);
        match File::create_new(&temporary) {
            Ok(_) => return Ok(temporary),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

struct DesktopDc(HDC);

impl Drop for DesktopDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe { ReleaseDC(None, self.0) };
        }
    }
}

struct MemoryDc(HDC);

impl Drop for MemoryDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { DeleteDC(self.0) };
        }
    }
}

struct Apartment;

impl Apartment {
    fn enter() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_keeps_thin_lines_and_partial_edge_blocks() {
        let mut bitmap = Bitmap {
            width: 641,
            height: 11,
            pixels: vec![255; 641 * 11 * 4],
        };
        bitmap.pixels[2 * 641 * 4..3 * 641 * 4].fill(0);
        let small = bitmap.thumbnail();
        assert_eq!((small.width, small.height), (129, 3));
        assert!(small.pixels[0] > 0 && small.pixels[0] < 255);
        assert_eq!(small.pixels.len(), 129 * 3 * 4);
        assert_eq!(small.pixels.last(), Some(&255));
    }

    #[test]
    fn writes_cropped_png_over_existing_file() -> Result<()> {
        let bitmap = Bitmap {
            width: 2,
            height: 2,
            pixels: vec![0, 0, 0, 255, 0, 0, 255, 255, 0, 0, 0, 255, 0, 255, 0, 255],
        };
        let crop = bitmap.crop(1, 0, 1, 2);
        assert_eq!(crop.pixels, [0, 0, 255, 255, 0, 255, 0, 255]);

        // CF_DIB uses bottom-up rows. Inspect the data without replacing the user's clipboard.
        let dib = crop.clipboard_data()?;
        unsafe {
            let header = GlobalLock(*dib).cast::<BITMAPINFOHEADER>();
            assert!(!header.is_null());
            assert_eq!(((*header).biWidth, (*header).biHeight), (1, 2));
            assert_eq!(
                slice::from_raw_parts(header.add(1).cast::<u8>(), 8),
                [0, 255, 0, 255, 0, 0, 255, 255]
            );
            let _ = GlobalUnlock(*dib);
        }

        let path = reserve_temp_file(&std::env::temp_dir().join("RCapture-test.png"))?;
        let saved = crop.save_png(&path).and_then(|()| Ok(fs::read(&path)?));
        let _ = fs::remove_file(path);
        let png = saved?;
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[16..24], &[0, 0, 0, 1, 0, 0, 0, 2]);
        Ok(())
    }
}
