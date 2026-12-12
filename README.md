# RCapture

**English** · [한국어](README.ko.md)

RCapture is a Windows screenshot editor inspired by Skitch. Its top priorities are **speed, a small footprint, and responsiveness**. Capture your screen, add arrows, shapes, or text, then paste the result into a chat or save it as a PNG.

Built in Rust with native Windows APIs, RCapture runs from a single executable.

**[Download RCapture.exe for Windows x64](https://github.com/Ahsrada/rcapture/releases/latest/download/RCapture.exe)** · [Privacy](#privacy) · [MIT License](LICENSE)

![RCapture editor showing a chart with a red arrow and a circle marking launch day](docs/editor.png)

## Capture and annotate

Run `RCapture.exe` and press `Win+Shift+S`, or click **New capture** in the editor. The capture toolbar opens on the monitor under the pointer. Click a capture mode or press its shortcut. The fourth button, **Open editor** (`E`), returns you to the editor without creating a new capture or changing the clipboard.

![Capture toolbar with Area, Window, Full screen, and Open editor buttons](docs/capture.png)

| Mode | How to capture |
| --- | --- |
| **Area** (`1`, default) | Drag to select an area. You can start dragging immediately and select across monitors. |
| **Window** (`2`) | Point to a window and click when it is highlighted. RCapture captures the client area by default. Hold `Shift` as you click to include the title bar and frame. |
| **Full screen** (`3`) | Point to a monitor and click when it is highlighted. |

Window mode crops the desktop as it looked when capture started. Overlapping windows stay visible in the image. Custom title bars can be part of the client area.

Press `Shift+Enter` to capture all monitors immediately in one image. Press `Esc` or right-click to cancel and keep the current clipboard contents.

RCapture copies the image to the clipboard. Press `Ctrl+V` to paste it, or click the preview in the lower-right corner of the screen to edit it. The preview stays up for four seconds by default. Hover to pause the countdown or click **×** to dismiss it.

![Capture preview in light mode](docs/preview.png) ![Capture preview in dark mode](docs/preview-dark.png)

1. Pick a tool on the left and drag on the image. Hold `Shift` for squares, circles, or lines and arrows at 45° intervals. Drag a handle to resize a shape.
2. Press `T` and click where you want text. Type in the field at the bottom to preview it on the image. Press `Enter` to finish or `Esc` to cancel. Drag the text to move it or double-click to edit it.
3. After editing, press `Ctrl+C` to copy the annotated bitmap, then paste it with `Ctrl+V` in another app.

After you draw a shape or add text, RCapture switches to **Select** (`V`). Undoing that addition with `Ctrl+Z` restores the tool you used. Redoing it with `Ctrl+Y` switches back to **Select**.

Choose a color and stroke width at the bottom. The thinnest stroke is selected by default. Click **+** beside the six colors to save a custom color. After that, click the swatch once to apply it or double-click to open the color picker. RCapture remembers the color across sessions. If an annotation is selected, the new color applies to it immediately.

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
| `E` on the capture toolbar | Open the editor |
| `Ctrl+N` | Start a new capture from the editor |
| `+` / `-` / `1` | Zoom in / Zoom out / Actual size |
| `V` | Select |
| `Q` | Arrow |
| `W` | Line |
| `E` in the editor | Rectangle |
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
- **Theme** — **Use system setting** follows the Windows app theme. Choose **Light** or **Dark** to keep RCapture in that mode. Changing the theme leaves your screenshots and annotation colors unchanged.
- **Default tool** — Choose which tool is active on each new capture. The initial choice is **Box** (`E`). Switching back to an older capture restores its last tool.
- **Start RCapture when I sign in** — Off by default. Turn it on to start with the editor hidden at Windows sign-in. If there is no tray icon and the global capture shortcut is unavailable, RCapture opens the editor. In **Settings**, click **Save** to retry the current shortcut, or choose a different one and save it. If you move the executable, turn this option off and enable it again from the new location.
- **Show icon in the system tray** — On by default. Right-click the icon for **New capture**, **Open editor**, **Settings**, and **Exit**.

### After capture

Every capture goes to the clipboard. In **Settings → After capture**, choose what happens next.

| Option | Behavior |
| --- | --- |
| **Open editor** | Open the capture in the editor without a preview. |
| **Show preview** (default) | Show a clickable thumbnail on the monitor under the pointer. The preview closes when you start editing that capture, copy an image in the editor, or start a new capture. |
| **Copy to clipboard only** | Copy silently, without a preview or a change of focus. |

With **Show preview** selected, enter a positive whole number in **Preview duration (ms)**. The default is `4000` (four seconds). For a shorter preview, try `1500` (1.5 seconds). The brief fade fits within that time and respects the Windows animation setting.

The last two options leave the editor window as it was. If copying fails, RCapture opens the editor so you can retry with `Ctrl+C`. Upgrading preserves your saved preference to open the editor or copy silently.

### Hide and reopen the editor

Click **X** to hide the editor and keep RCapture running, even if the tray icon is off. Minimizing hides the editor when the tray icon is on. With the tray icon off, minimizing keeps the editor on the taskbar.

For silent background captures, select **Copy to clipboard only**, turn off **Show icon in the system tray**, and hide the editor with **X**.

To reopen a hidden editor, press your capture shortcut, then press `E` or click **Open editor**. You can also run `RCapture.exe` again or left-click the tray icon if it is visible.

If an elevated window such as Task Manager has focus, Windows may handle `Win+Shift+S` itself. Choose an available shortcut such as `Ctrl+Shift+1` in **Settings**, or use **New capture** from the tray.

### Exit and remove RCapture

To quit, click **Exit RCapture** in **Settings** or choose **Exit** from the tray menu.

To remove RCapture, turn off **Start RCapture when I sign in** in **Settings** and click **Save**. Quit RCapture, then delete `RCapture.exe`.

## Privacy

RCapture runs offline. It sends no screenshots, keystrokes, or usage statistics to a server. Starting a capture takes a temporary snapshot of the desktop across all monitors. RCapture keeps up to three editable captures in memory and clears its capture history when you exit. Press `Ctrl+S` to save a PNG to a location you choose.

RCapture automatically copies each completed capture to the Windows clipboard. Press `Ctrl+C` to copy the edited image. Quitting RCapture leaves the clipboard intact. Windows manages clipboard history and cross-device sync under **Settings → System → Clipboard**.

RCapture registers your global capture shortcut with Windows. If Windows cannot register the default `Win+Shift+S`, RCapture tries a keyboard hook to detect that combination. The hook keeps only the current keypress state.

RCapture stores your capture shortcut, language, theme, preview duration, default tool, custom color, and editor and tray preferences under `HKEY_CURRENT_USER\Software\RCapture`. If you enable startup at sign-in, RCapture stores the executable path in the `RCapture` value under `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`. Turning off startup removes that value.

## Build from source

On Windows, install Git, stable Rust with the MSVC toolchain, the Visual Studio C++ Build Tools, and the Windows SDK.

```powershell
git clone https://github.com/Ahsrada/rcapture.git
cd rcapture
cargo build --release --locked
.\target\release\RCapture.exe
```

Run the tests with `cargo test --locked`. RCapture uses GDI for screen capture, Direct2D and DirectWrite for annotations, and Windows Imaging Component for PNG export.
