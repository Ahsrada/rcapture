# RCapture

**English** · [한국어](README.ko.md)

RCapture is a lightweight Windows screenshot editor inspired by Skitch. Capture part of your screen, point out what matters with arrows, shapes, and text, then paste the result into a chat or save it as a PNG.

Built in Rust with native Windows APIs, RCapture runs from a single executable. Screenshots and edit history stay in memory while you work.

![RCapture editor showing a chart with a red arrow and a circle marking launch day](docs/editor.png)

## Capture and annotate

1. Run `RCapture.exe`. Press `Win+Shift+S` and drag to select an area. Press `Esc` or right-click to cancel.
2. Pick a tool on the left and drag on the image. Use the bottom toolbar to change the color and stroke width. Drag a shape’s handles to resize it.
3. Press `T` and click where you want text. Type in the field at the bottom to preview it on the image. Press `Enter` to finish or `Esc` to cancel. Drag the text to move it or double-click to edit it.
4. Press `Ctrl+C` to copy the image as a bitmap, then paste it with `Ctrl+V` in another app. Press `Ctrl+S` to save a PNG.

The clipboard and PNG contain a single, flattened image. You can keep editing individual annotations in RCapture until you replace the capture or exit.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Win+Shift+S` | Capture from any app (default) |
| `Ctrl+N` | Start a new capture from the editor |
| `V` / `A` / `L` | Select / Arrow / Line |
| `R` / `O` / `T` | Rectangle / Oval / Text |
| `Delete` | Delete the selected annotation |
| `Ctrl+Z` | Undo |
| `Ctrl+Y` or `Ctrl+Shift+Z` | Redo |
| `Ctrl+C` / `Ctrl+S` | Copy bitmap / Save PNG |
| `Ctrl+,` | Open settings |

## Settings and system tray

Open **Settings** in the top-right corner or right-click the tray icon and choose **Settings**. Click **Save** to apply changes to your Windows account.

- **Capture shortcut** — While RCapture is running, the default `Win+Shift+S` opens RCapture instead of the Windows Snipping Tool. Choose another shortcut or exit RCapture to return it to Windows. Select **Use default** to restore the original shortcut. If a shortcut is unavailable, use `Ctrl+N` in the editor.
- **Language** — Choose English (default) or 한국어.
- **Start RCapture when I sign in** — Start in the tray at Windows sign-in. This is off by default. If you move the executable, turn this option off and enable it again from the new location.

When you close the window with **X** or minimize it, RCapture stays in the system tray and keeps your edits. Click the tray icon to start a new capture. Right-click and choose **Open editor** to resume editing or **Exit** to quit.

## Build from source

On Windows, install Git, stable Rust with the MSVC toolchain, the Visual Studio C++ Build Tools, and the Windows SDK.

```powershell
git clone https://github.com/Ahsrada/rcapture.git
cd rcapture
cargo build --release --locked
.\target\release\RCapture.exe
```

Run the tests with `cargo test --locked`. RCapture uses GDI for screen capture, Direct2D and DirectWrite for annotations, and Windows Imaging Component for PNG export.
