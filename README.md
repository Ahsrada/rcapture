# RCapture

**English** · [한국어](README.ko.md)

RCapture is a Windows screenshot editor inspired by Skitch. Its top priorities are **speed, a small footprint, and responsiveness**. Capture your screen, add arrows, shapes, or text, then paste the result into a chat or save it as a PNG.

Built in Rust with native Windows APIs, RCapture runs from a single executable.

**[Download RCapture.exe for Windows x64](https://github.com/Ahsrada/rcapture/releases/latest/download/RCapture.exe)** · [Release notes](https://github.com/Ahsrada/rcapture/releases/latest) · [Privacy](#privacy) · [MIT License](LICENSE)

![RCapture editor showing a chart with a red arrow and a circle marking launch day](docs/editor.png)

## Capture and annotate

Run `RCapture.exe` and press `Win+Shift+S`, or click **New capture** in the editor. The capture toolbar opens on the monitor under the pointer. Click a mode on the toolbar or press its shortcut.

![Capture toolbar with Area, Window and Full screen modes](docs/capture.png)

| Mode | How to capture |
| --- | --- |
| **Area** (`1`, default) | Drag to select an area. You can start dragging immediately and select across monitors. |
| **Window** (`2`) | Point to a window and click when it is highlighted. RCapture captures the client area by default. Hold `Shift` as you click to include the title bar and frame. |
| **Full screen** (`3`) | Point to a monitor and click when it is highlighted. |

Window mode crops the desktop as it looked when capture started. Overlapping windows stay visible in the image. Custom title bars can be part of the client area.

Press `Shift+Enter` to capture all monitors immediately in one image. RCapture copies the image to the clipboard as soon as you capture it. Press `Esc` or right-click to cancel and keep the current clipboard contents.

1. Pick a tool on the left and drag on the image. Hold `Shift` for squares, circles, or lines and arrows at 45° intervals. Drag a handle to resize a shape. Choose the color and stroke width at the bottom. On first launch, RCapture selects the thinnest stroke width.
2. Press `T` and click where you want text. Type in the field at the bottom to preview it on the image. Press `Enter` to finish or `Esc` to cancel. Drag the text to move it or double-click to edit it.
3. After editing, press `Ctrl+C` to copy the annotated bitmap, then paste it with `Ctrl+V` in another app.

## Capture history

Below **Text** in the left toolbar, RCapture shows the open capture and up to two others, newest first. A red outline marks the open capture. To remove another capture, click the **X** in the upper-right corner of its thumbnail.

Click a thumbnail to switch captures. The top thumbnail always opens the newest capture. Each capture keeps its edits, undo history, zoom level, and pan position.

When you take a new capture, RCapture keeps the capture you had open without asking you to save it. If the list already has three captures, RCapture removes the oldest of the other two.

History is cleared when you exit. RCapture only asks about unsaved edits in the open capture, so open each capture you want to keep and press `Ctrl+S` to save it as a PNG. The clipboard and PNG contain a single, flattened image.

## Zoom and pan

Every capture opens at **100%**. Resizing the window keeps the zoom level. Use the **−** and **+** buttons at the bottom, the keyboard, or the mouse wheel over the image to zoom from 5% to 800%. Click the percentage or press `1` to return to 100%.

When zoomed in or when the image exceeds the window, hold `Space` for the hand cursor and drag with the left mouse button to pan. You can also drag with the middle mouse button. Copy and save always use the entire image at its original resolution.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Win+Shift+S` | Capture from any app (default) |
| `Ctrl+N` | Start a new capture from the editor |
| `+` / `-` / `1` | Zoom in / Zoom out / Actual size |
| `V` | Select |
| `Q` | Arrow |
| `W` | Line |
| `E` | Rectangle |
| `R` | Oval |
| `T` | Text |
| `Delete` | Delete the selected annotation |
| `Ctrl+Z` | Undo |
| `Ctrl+Y` or `Ctrl+Shift+Z` | Redo |
| `Ctrl+C` / `Ctrl+S` | Copy bitmap / Save PNG |
| `Ctrl+,` | Open settings |
| `?` or `F1` | Open shortcut help |

Editor shortcuts work in both English and Korean input modes. RCapture pauses them during text entry. Press `Enter` to confirm the text or `Esc` to cancel.

## Settings and system tray

Open **Settings** in the top-right corner or right-click the tray icon and choose **Settings**. Click **Save** to apply changes to your Windows account.

- **Capture shortcut** — While RCapture is running, the default `Win+Shift+S` opens RCapture instead of the Windows Snipping Tool. Choose another shortcut or exit RCapture to return it to Windows. Select **Use default** to restore the original shortcut. If a shortcut is unavailable, use `Ctrl+N` in the editor.
- **Language** — Choose English (default) or 한국어.
- **Open editor after capture** — On by default. Turn it off to copy the capture without opening the editor. Reopen the editor from the tray, or from the taskbar if the tray icon is off, to edit your latest capture.
- **Start RCapture when I sign in** — Start in the tray at Windows sign-in, or minimized on the taskbar if the tray icon is off. This is off by default. If you move the executable, turn this option off and enable it again from the new location.
- **Show icon in the system tray** — On by default. Turn it off to minimize to the taskbar and quit with **X**.

With the tray icon on, closing or minimizing the window keeps RCapture running with your edits intact. Click the tray icon to reopen the editor. Right-click and choose **New capture** to open the capture toolbar or **Exit** to quit.

If an elevated window such as Task Manager has focus, Windows may handle `Win+Shift+S` itself. Choose an available shortcut such as `Ctrl+Shift+1` in **Settings**, or use **New capture** from the tray.

To remove RCapture, turn off **Start RCapture when I sign in** in **Settings** and click **Save**. Quit RCapture, then delete `RCapture.exe`.

## Privacy

RCapture runs offline. It sends no screenshots, keystrokes, or usage statistics to a server. Starting a capture takes a temporary snapshot of the desktop across all monitors. RCapture keeps up to three editable captures in memory and clears its capture history when you exit. Press `Ctrl+S` to save a PNG to a location you choose.

RCapture automatically copies each completed capture to the Windows clipboard. Press `Ctrl+C` to copy the edited image. Quitting RCapture leaves the clipboard intact. Windows manages clipboard history and cross-device sync under **Settings → System → Clipboard**.

RCapture registers your global capture shortcut with Windows. If Windows cannot register the default `Win+Shift+S`, RCapture tries a keyboard hook to detect that combination. The hook keeps only the current keypress state.

RCapture stores your capture shortcut, language, and editor and tray preferences under `HKEY_CURRENT_USER\Software\RCapture`. If you enable startup at sign-in, RCapture stores the executable path in the `RCapture` value under `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`. Turning off startup removes that value.

## Build from source

On Windows, install Git, stable Rust with the MSVC toolchain, the Visual Studio C++ Build Tools, and the Windows SDK.

```powershell
git clone https://github.com/Ahsrada/rcapture.git
cd rcapture
cargo build --release --locked
.\target\release\RCapture.exe
```

Run the tests with `cargo test --locked`. RCapture uses GDI for screen capture, Direct2D and DirectWrite for annotations, and Windows Imaging Component for PNG export.

### Automated builds and releases

[GitHub Actions](https://github.com/Ahsrada/rcapture/actions/workflows/windows.yml) tests and builds the Windows x64 executable on pull requests, pushes to `main`, and manual runs. To publish a release, commit the new version in `Cargo.toml` and `Cargo.lock`, then push a matching tag such as `v0.2.1`. Only a new version tag publishes the verified executable and its SHA-256 checksum.
