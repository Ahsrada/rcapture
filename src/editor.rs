use crate::{
    Bitmap, CLEAR_NOTICE,
    model::{Document, Kind, Mark, Point},
    refresh,
    render::Renderer,
    settings::Language,
    ui::{self, Layout, RectExt},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::EM_SETSEL, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, Owned, Result, w},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Arrow,
    Line,
    Rect,
    Oval,
    Text,
}

pub const TOOLS: [(Tool, u8, &str, &str); 6] = [
    (Tool::Select, b'V', "Select", "선택"),
    (Tool::Arrow, b'Q', "Arrow", "화살표"),
    (Tool::Line, b'W', "Line", "직선"),
    (Tool::Rect, b'E', "Box", "사각형"),
    (Tool::Oval, b'R', "Oval", "타원"),
    (Tool::Text, b'T', "Text", "텍스트"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Capture,
    Settings,
    Help,
    Copy,
    Save,
    Undo,
    Redo,
    Delete,
    ZoomIn,
    ZoomOut,
    ActualSize,
    Tool(Tool),
    Color(u32),
    Width(u8),
    FinishText(bool),
}

#[derive(Clone, Copy)]
enum Motion {
    Draw,
    Move,
    Start,
    End,
}

struct Drag {
    mode: Motion,
    start: Point,
    original: Mark,
    changed: bool,
}

struct TextEdit {
    index: Option<usize>,
    draft: Mark,
}

pub struct Editor {
    hwnd: HWND,
    pub input: HWND,
    text: Option<TextEdit>,
    input_font: Owned<HFONT>,
    pub lang: Language,
    pub base: Bitmap,
    output: Bitmap,
    pub doc: Document,
    pub tool: Tool,
    pub color: u32,
    pub width: u8,
    pub hover: Option<Action>,
    pub notice: &'static str,
    renderer: Renderer,
    dirty: bool,
    drag: Option<Drag>,
    zoom: u16,
    focus: Point,
    wheel_delta: i32,
    pan: Option<(Point, bool)>,
    space_down: bool,
}

impl Editor {
    pub fn new(hwnd: HWND) -> Result<Self> {
        let input = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                None,
                WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                None,
                None,
            )?
        };
        Ok(Self {
            hwnd,
            input,
            text: None,
            input_font: Owned::default(),
            lang: Language::English,
            base: Bitmap::default(),
            output: Bitmap::default(),
            doc: Document::default(),
            tool: Tool::Arrow,
            color: ui::COLORS[0],
            width: 6,
            hover: None,
            notice: "",
            renderer: Renderer::new()?,
            dirty: false,
            drag: None,
            zoom: 100,
            focus: Point::default(),
            wheel_delta: 0,
            pan: None,
            space_down: false,
        })
    }

    pub fn load(&mut self, base: Bitmap) {
        self.base = base;
        self.space_down = false;
        self.actual_size();
        self.output = Bitmap::default();
        self.doc = Document::default();
        self.dirty = false;
        self.notice = "";
        self.tool = Tool::Arrow;
        self.hover = None;
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some() || self.pan.is_some()
    }

    pub fn layout(&self) -> Layout {
        Layout::new(self.hwnd, &self.base, self.zoom, self.focus)
    }

    fn actual_size(&mut self) {
        self.zoom = 100;
        self.wheel_delta = 0;
        self.focus = Point {
            x: self.base.width as f32 / 2.,
            y: self.base.height as f32 / 2.,
        };
        refresh(self.hwnd);
    }

    // Keep this image point under the cursor as the scale or cursor changes.
    fn anchor(&mut self, source: Point, cursor: POINT, center: POINT) {
        let scale = self.zoom as f32 / 100.;
        self.focus = Point {
            x: source.x + (center.x - cursor.x) as f32 / scale,
            y: source.y + (center.y - cursor.y) as f32 / scale,
        };
        refresh(self.hwnd);
    }

    fn zoom_by(&mut self, steps: i32, cursor: Option<POINT>) {
        const LEVELS: &[u16] = &[
            5, 10, 15, 20, 25, 33, 50, 67, 75, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400,
            500, 600, 800,
        ];
        let i = LEVELS.partition_point(|&z| z < self.zoom) as i32;
        let next = LEVELS[(i + steps).clamp(0, LEVELS.len() as i32 - 1) as usize];
        if self.zoom == next {
            return;
        }
        let l = self.layout();
        let p = cursor.filter(|&p| l.on_image(p)).unwrap_or(l.center());
        self.zoom = next;
        self.anchor(l.source(p), p, l.center());
    }

    pub fn wheel(&mut self, p: POINT, delta: i32) {
        if self.dragging() || !self.layout().canvas.contains(p) {
            return;
        }
        self.wheel_delta += delta;
        let steps = self.wheel_delta / WHEEL_DELTA as i32;
        self.wheel_delta %= WHEEL_DELTA as i32;
        if steps != 0 {
            self.zoom_by(steps, Some(p));
        }
    }

    pub fn begin_pan(&mut self, p: POINT, middle: bool) {
        let l = self.layout();
        if !self.dragging() && l.canvas.contains(p) && l.can_pan() {
            self.pan = Some((l.source(p), middle));
            self.hover = None;
            unsafe {
                SetCapture(self.hwnd);
            }
            ui::cursor(IDC_SIZEALL);
        }
    }

    fn space_pan(&self, l: &Layout, p: POINT) -> bool {
        self.space_down && !self.editing_text() && l.canvas.contains(p) && l.can_pan()
    }

    pub fn modifier_changed(&mut self, key: VIRTUAL_KEY, down: bool) {
        if key == VK_SPACE {
            self.space_down = down;
        }
        if (key == VK_SPACE && !self.dragging()) || (key == VK_SHIFT && self.drag.is_some()) {
            let mut p = POINT::default();
            unsafe {
                if GetCursorPos(&mut p).is_ok()
                    && ScreenToClient(self.hwnd, &mut p).as_bool()
                    && (self.dragging() || self.layout().client.contains(p))
                {
                    self.motion(p);
                }
            }
        }
    }

    pub fn end_pan(&mut self, p: POINT, middle: bool) {
        if self.pan.is_some_and(|(_, button)| button == middle) {
            self.motion(p);
            self.pan = None;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.motion(p);
        }
    }

    pub fn image(&self) -> &Bitmap {
        if (self.doc.marks.is_empty() && !self.editing_text()) || self.output.width == 0 {
            &self.base
        } else {
            &self.output
        }
    }

    pub fn render(&mut self) -> Result<()> {
        if self.dirty {
            if let Some(edit) = &self.text {
                let marks = self
                    .doc
                    .marks
                    .iter()
                    .enumerate()
                    .map(|(i, mark)| {
                        if edit.index == Some(i) {
                            &edit.draft
                        } else {
                            mark
                        }
                    })
                    .chain(edit.index.is_none().then_some(&edit.draft));
                self.renderer.draw(&self.base, marks, &mut self.output)?;
            } else if !self.doc.marks.is_empty() {
                self.renderer
                    .draw(&self.base, &self.doc.marks, &mut self.output)?;
            }
            self.dirty = false;
        }
        Ok(())
    }

    fn changed(&mut self) {
        self.dirty = true;
        self.notice = "";
        refresh(self.hwnd);
    }

    pub fn notify(&mut self, message: &'static str) {
        self.notice = message;
        unsafe {
            SetTimer(Some(self.hwnd), CLEAR_NOTICE, 1800, None);
        }
        refresh(self.hwnd);
    }

    fn save(&mut self) -> Result<bool> {
        self.render()?;
        if self.image().save_as(self.hwnd, self.lang)? {
            self.doc.saved();
            self.notify(self.lang.t("Saved as PNG", "PNG로 저장했습니다"));
            return Ok(true);
        }
        Ok(false)
    }

    pub fn may_discard(&mut self) -> Result<bool> {
        if !self.doc.modified() {
            return Ok(true);
        }
        let answer = unsafe {
            MessageBoxW(
                Some(self.hwnd),
                &HSTRING::from(self.lang.t(
                    "Save the edited image as a PNG?\nUnsaved edits will be lost.",
                    "편집한 이미지를 PNG로 저장할까요?\n저장하지 않으면 편집 내용이 사라집니다.",
                )),
                w!("RCapture"),
                MB_YESNOCANCEL | MB_ICONQUESTION,
            )
        };
        match answer {
            IDYES => self.save(),
            IDNO => Ok(true),
            _ => Ok(false),
        }
    }

    pub fn act(&mut self, action: Action) -> Result<()> {
        if self.base.width == 0 || self.dragging() {
            return Ok(());
        }
        match action {
            Action::Capture | Action::Settings | Action::Help => unreachable!(),
            Action::ZoomIn | Action::ZoomOut | Action::ActualSize => {
                if action == Action::ActualSize {
                    self.actual_size();
                } else {
                    self.zoom_by(if action == Action::ZoomIn { 1 } else { -1 }, None);
                }
                return Ok(());
            }
            Action::Copy => {
                self.render()?;
                self.image().copy(self.hwnd)?;
                self.notify(self.lang.t("Copied", "복사됨"));
                return Ok(());
            }
            Action::Save => {
                self.save()?;
                return Ok(());
            }
            Action::FinishText(commit) => return self.finish_text(commit),
            Action::Undo => self.doc.undo(),
            Action::Redo => self.doc.redo(),
            Action::Delete => self.doc.delete(),
            Action::Tool(tool) => {
                self.tool = tool;
                self.doc.selected = None;
                refresh(self.hwnd);
                return Ok(());
            }
            Action::Color(_) | Action::Width(_) => {
                if let Action::Color(color) = action {
                    self.color = color;
                }
                if let Action::Width(width) = action {
                    self.width = width;
                }
                if let Some(i) = self.doc.selected {
                    let mut m = self.doc.marks[i].clone();
                    m.color = self.color;
                    m.width = self.width as f32;
                    if let Kind::Text(text) = &m.kind {
                        let (w, h) = self.renderer.text_size(text, m.width)?;
                        m.b = Point {
                            x: m.a.x + w,
                            y: m.a.y + h,
                        };
                    }
                    if self.doc.marks[i] != m {
                        self.doc.record();
                        self.doc.marks[i] = m;
                    }
                } else {
                    refresh(self.hwnd);
                    return Ok(());
                }
            }
        }
        self.changed();
        Ok(())
    }

    pub fn key(&mut self, key: usize) -> Option<Action> {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        self.shortcut(key, ctrl, shift)
    }

    fn shortcut(&mut self, key: usize, ctrl: bool, shift: bool) -> Option<Action> {
        if self.editing_text() {
            return None;
        }
        if key == VK_ESCAPE.0 as usize {
            self.cancel_drag();
            self.doc.selected = None;
            self.tool = Tool::Select;
            refresh(self.hwnd);
            return None;
        }
        if self.dragging() {
            return None;
        }
        match VIRTUAL_KEY(key as u16) {
            VK_OEM_PLUS | VK_ADD => return Some(Action::ZoomIn),
            VK_OEM_MINUS | VK_SUBTRACT => return Some(Action::ZoomOut),
            VK_1 | VK_NUMPAD1 if !ctrl => return Some(Action::ActualSize),
            VK_F1 if !ctrl => return Some(Action::Help),
            VK_OEM_2 if shift && !ctrl => return Some(Action::Help),
            _ => {}
        }
        if ctrl {
            return match key as u8 {
                key if key == VK_OEM_COMMA.0 as u8 => Some(Action::Settings),
                b'N' => Some(Action::Capture),
                b'C' => Some(Action::Copy),
                b'S' => Some(Action::Save),
                b'Z' if shift => Some(Action::Redo),
                b'Z' => Some(Action::Undo),
                b'Y' => Some(Action::Redo),
                _ => None,
            };
        }
        if key == VK_DELETE.0 as usize {
            return Some(Action::Delete);
        }
        TOOLS
            .iter()
            .find(|(_, k, _, _)| usize::from(*k) == key)
            .map(|&(tool, ..)| Action::Tool(tool))
    }

    fn begin_text(&mut self, a: Point, index: Option<usize>) -> Result<()> {
        let draft = match index {
            Some(i) => self.doc.marks[i].clone(),
            None => Mark {
                a,
                b: a,
                kind: Kind::Text(String::new()),
                color: self.color,
                width: self.width as f32,
            },
        };
        let Kind::Text(value) = &draft.kind else {
            return Ok(());
        };
        unsafe {
            SetWindowTextW(self.input, &HSTRING::from(value.as_str()))?;
            self.text = Some(TextEdit { index, draft });
            self.layout_input()?;
            let _ = ShowWindow(self.input, SW_SHOW);
            let _ = SetFocus(Some(self.input));
            SendMessageW(self.input, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        self.changed();
        Ok(())
    }

    pub fn layout_input(&mut self) -> Result<()> {
        if !self.editing_text() {
            return Ok(());
        }
        let l = self.layout();
        let field = l.text_field().inset(l.px(8));
        unsafe {
            let font = ui::font(l.px(16), false);
            SendMessageW(self.input, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
            self.input_font = font;
            MoveWindow(
                self.input,
                field.left,
                field.top,
                field.width().max(1),
                field.height(),
                true,
            )
        }
    }

    pub fn preview_text(&mut self) -> Result<()> {
        let Some(edit) = &mut self.text else {
            return Ok(());
        };
        let mut buf = vec![0u16; unsafe { GetWindowTextLengthW(self.input) } as usize + 1];
        let n = unsafe { GetWindowTextW(self.input, &mut buf) };
        let text = String::from_utf16_lossy(&buf[..n as usize]);
        let mark = &mut edit.draft;
        if matches!(&mark.kind,Kind::Text(old) if *old==text) {
            return Ok(());
        }
        let (w, h) = self.renderer.text_size(&text, mark.width)?;
        mark.b = Point {
            x: mark.a.x + w,
            y: mark.a.y + h,
        };
        mark.kind = Kind::Text(text);
        self.changed();
        Ok(())
    }

    pub fn finish_text(&mut self, commit: bool) -> Result<()> {
        if commit {
            self.preview_text()?;
        }
        let Some(TextEdit { index, draft }) = self.text.take() else {
            return Ok(());
        };
        if commit
            && matches!(&draft.kind,Kind::Text(s) if !s.trim().is_empty())
            && index.is_none_or(|i| self.doc.marks[i] != draft)
        {
            self.doc.record();
            if let Some(i) = index {
                self.doc.marks[i] = draft;
            } else {
                self.doc.marks.push(draft);
                self.doc.selected = Some(self.doc.marks.len() - 1);
            }
        }
        unsafe {
            let _ = ShowWindow(self.input, SW_HIDE);
            let _ = SetFocus(Some(self.hwnd));
        }
        self.changed();
        Ok(())
    }

    pub fn empty_text_anchor(&self) -> Option<Point> {
        self.text
            .as_ref()
            .filter(|edit| matches!(&edit.draft.kind,Kind::Text(s) if s.is_empty()))
            .map(|edit| edit.draft.a)
    }

    pub fn editing_text(&self) -> bool {
        self.text.is_some()
    }

    pub fn down(&mut self, p: POINT, double: bool) -> Result<Option<Action>> {
        if self.dragging() {
            return Ok(None);
        }
        let l = self.layout();
        if self.space_pan(&l, p) {
            self.begin_pan(p, false);
            return Ok(None);
        }
        let had_text = self.editing_text();
        let button = l.action(p, had_text);
        if matches!(button, Some(Action::FinishText(_))) {
            return Ok(button);
        }
        self.finish_text(true)?;
        if button.is_some() || !l.on_image(p) {
            return Ok(button);
        }
        let a = l.source(p);
        let tol = l.px(6) as f32 / l.scale;
        if had_text
            && !self
                .doc
                .selected
                .is_some_and(|i| self.doc.marks[i].hit(a, tol))
        {
            return Ok(None);
        }
        let mut mode = Motion::Move;
        let handle = self.doc.selected.filter(|&i| {
            let m = &self.doc.marks[i];
            if matches!(m.kind, Kind::Text(_)) {
                return false;
            }
            for (point, action) in [(m.a, Motion::Start), (m.b, Motion::End)] {
                if (a.x - point.x).hypot(a.y - point.y) <= tol * 1.5 {
                    mode = action;
                    return true;
                }
            }
            false
        });
        self.doc.selected = handle.or_else(|| self.doc.pick(a, tol));
        refresh(self.hwnd);
        let original = if let Some(i) = self.doc.selected {
            let m = &self.doc.marks[i];
            self.color = m.color;
            self.width = m.width as u8;
            if matches!(m.kind, Kind::Text(_)) && double {
                self.begin_text(m.a, Some(i))?;
                return Ok(None);
            }
            m.clone()
        } else {
            mode = Motion::Draw;
            let kind = match self.tool {
                Tool::Select => {
                    self.begin_pan(p, false);
                    return Ok(None);
                }
                Tool::Text => {
                    self.begin_text(a, None)?;
                    return Ok(None);
                }
                Tool::Arrow => Kind::Arrow,
                Tool::Line => Kind::Line,
                Tool::Rect => Kind::Rectangle,
                Tool::Oval => Kind::Ellipse,
            };
            Mark {
                a,
                b: a,
                kind,
                color: self.color,
                width: self.width as f32,
            }
        };
        self.drag = Some(Drag {
            mode,
            start: a,
            original,
            changed: false,
        });
        unsafe {
            SetCapture(self.hwnd);
        }
        Ok(None)
    }

    pub fn motion(&mut self, p: POINT) {
        let l = self.layout();
        if let Some((source, _)) = self.pan {
            ui::cursor(IDC_SIZEALL);
            self.anchor(source, p, l.center());
            return;
        }
        let Some(d) = &mut self.drag else {
            let hover = l.action(p, self.editing_text());
            if self.hover != hover {
                self.hover = hover;
                refresh(self.hwnd);
            }
            let cursor = if hover.is_some() || self.space_pan(&l, p) {
                IDC_HAND
            } else if !l.on_image(p) {
                IDC_ARROW
            } else if self
                .doc
                .pick(l.source(p), l.px(6) as f32 / l.scale)
                .is_some()
            {
                IDC_SIZEALL
            } else {
                match self.tool {
                    Tool::Select if l.can_pan() => IDC_SIZEALL,
                    Tool::Select => IDC_ARROW,
                    Tool::Text => IDC_IBEAM,
                    _ => IDC_CROSS,
                }
            };
            ui::cursor(cursor);
            return;
        };
        let (min, max) = l.visible_bounds();
        let mut end = l.source(p);
        end.x = end.x.clamp(min.x, max.x);
        end.y = end.y.clamp(min.y, max.y);
        if !matches!(d.mode, Motion::Move) && unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 {
            let fixed = if matches!(d.mode, Motion::Start) {
                d.original.b
            } else {
                d.original.a
            };
            end = d.original.kind.constrained(fixed, end, min, max);
        }
        let dx = end.x - d.start.x;
        let dy = end.y - d.start.y;
        if !d.changed {
            if dx.hypot(dy) * l.scale < 2.0 {
                return;
            }
            d.changed = true;
            if matches!(d.mode, Motion::Draw) {
                self.doc.selected = Some(self.doc.marks.len());
                self.doc.marks.push(d.original.clone());
            }
        }
        let Some(i) = self.doc.selected else { return };
        let m = &mut self.doc.marks[i];
        match d.mode {
            Motion::Draw | Motion::End => m.b = end,
            Motion::Start => m.a = end,
            Motion::Move => {
                m.clone_from(&d.original);
                m.shift(dx, dy);
            }
        }
        self.changed();
    }

    pub fn up(&mut self, p: POINT) {
        if self.pan.is_some() {
            self.end_pan(p, false);
        } else if self.drag.is_some() {
            self.motion(p);
            if let Some(d) = self.drag.take().filter(|d| d.changed) {
                let mut before = self.doc.marks.clone();
                if matches!(d.mode, Motion::Draw) {
                    before.pop();
                } else if let Some(i) = self.doc.selected {
                    before[i] = d.original;
                }
                if before != self.doc.marks {
                    self.doc.record_before(before);
                }
            }
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    pub fn cancel_drag(&mut self) {
        self.space_down = false;
        if self.pan.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if let Some(d) = self.drag.take() {
            if d.changed {
                if matches!(d.mode, Motion::Draw) {
                    self.doc.marks.pop();
                    self.doc.selected = None;
                } else if let Some(i) = self.doc.selected {
                    self.doc.marks[i] = d.original;
                }
                self.changed();
            }
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }
}

#[cfg(test)]
fn with_editor(check: impl FnOnce(&mut Editor) -> Result<()>) -> Result<()> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let window = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            900,
            600,
            None,
            None,
            None,
            None,
        )?;
        let result = check(&mut Editor::new(window)?);
        DestroyWindow(window)?;
        CoUninitialize();
        result
    }
}

#[test]
fn tools_and_help_use_shortcuts_only_outside_text_entry() -> Result<()> {
    with_editor(|e| {
        let tools = [
            Tool::Select,
            Tool::Arrow,
            Tool::Line,
            Tool::Rect,
            Tool::Oval,
            Tool::Text,
        ];
        for (key, tool) in b"VQWERT".iter().copied().zip(tools) {
            let plain = MSG {
                hwnd: e.hwnd,
                wParam: WPARAM(key as usize),
                ..Default::default()
            };
            let scan = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC) };
            let ime = MSG {
                wParam: WPARAM(VK_PROCESSKEY.0 as usize),
                lParam: LPARAM((scan << 16) as isize),
                ..plain
            };
            for msg in [plain, ime] {
                assert!(
                    e.shortcut(crate::editor_key(&msg), false, false) == Some(Action::Tool(tool))
                );
            }
        }
        let slash = VK_OEM_2.0 as usize;
        assert!(e.shortcut(slash, false, false).is_none());
        assert!(e.shortcut(slash, false, true) == Some(Action::Help));
        assert!(e.shortcut(VK_F1.0 as usize, false, false) == Some(Action::Help));
        e.begin_text(Point::default(), None)?;
        for key in b"VQWERT1CSN" {
            assert!(e.shortcut(*key as usize, false, false).is_none());
            assert!(e.shortcut(*key as usize, true, false).is_none());
        }
        assert!(e.shortcut(slash, false, true).is_none());
        assert!(e.shortcut(VK_F1.0 as usize, false, false).is_none());
        e.finish_text(false)?;
        assert!(e.shortcut(b'Q' as usize, false, false) == Some(Action::Tool(Tool::Arrow)));
        Ok(())
    })
}

#[test]
fn space_pans_large_and_zoomed_images_and_shift_constrains_drawing() -> Result<()> {
    with_editor(|e| unsafe {
        let mut original = [0; 256];
        GetKeyboardState(&mut original)?;
        let start = POINT { x: 450, y: 290 };
        let end = POINT { x: 485, y: 301 };
        for (width, height) in [(1400, 900), (240, 120)] {
            e.load(Bitmap {
                width,
                height,
                ..Default::default()
            });
            if width == 240 {
                e.act(Action::ZoomIn)?;
            }
            let before = e.layout().image;
            e.modifier_changed(VK_SPACE, true);
            e.motion(start);
            assert_eq!(GetCursor(), LoadCursorW(None, IDC_HAND)?);
            e.down(start, false)?;
            assert_eq!(GetCursor(), LoadCursorW(None, IDC_SIZEALL)?);
            e.up(end);
            e.modifier_changed(VK_SPACE, false);
            let after = e.layout().image;
            assert_eq!((after.left - before.left, after.top - before.top), (35, 11));
            assert!(e.doc.marks.is_empty() && !e.doc.modified());
        }
        SetKeyboardState(&[0; 256])?;
        e.motion(start);
        assert_eq!(GetCursor(), LoadCursorW(None, IDC_CROSS)?);
        e.act(Action::Tool(Tool::Rect))?;
        e.down(start, false)?;
        e.motion(end);
        let free = e.doc.marks[0].b;
        let mut shifted = [0; 256];
        shifted[VK_SHIFT.0 as usize] = 0x80;
        SetKeyboardState(&shifted)?;
        e.motion(end);
        let square = &e.doc.marks[0];
        assert!(((square.b.x - square.a.x) - (square.b.y - square.a.y)).abs() < 0.001);
        SetKeyboardState(&[0; 256])?;
        e.motion(end);
        assert_eq!(e.doc.marks[0].b, free);
        e.up(end);
        SetKeyboardState(&original)?;
        Ok(())
    })
}

#[test]
fn zoom_and_pan_only_change_the_view() -> Result<()> {
    with_editor(|e| {
        e.load(Bitmap {
            width: 1200,
            height: 800,
            pixels: [255; 4].repeat(1200 * 800),
        });
        let initial = e.layout();
        assert_eq!((initial.image.width(), initial.image.height()), (1200, 800));
        let cursor = POINT { x: 380, y: 225 };
        let anchor = initial.source(cursor);
        e.wheel(cursor, 60);
        assert_eq!(e.zoom, 100);
        e.wheel(cursor, 60);
        assert!(e.zoom > 100);
        let zoomed = e.layout();
        assert_eq!(zoomed.screen(anchor), cursor);
        let moved = POINT { x: 430, y: 245 };
        e.begin_pan(cursor, true);
        e.end_pan(moved, true);
        assert_eq!(e.layout().screen(anchor), moved);
        assert!(!e.doc.modified());
        e.down(moved, false)?;
        e.up(POINT { x: 515, y: 315 });
        e.render()?;
        assert_eq!(e.layout().screen(e.doc.marks[0].a), moved);
        let edited = e.image().pixels.clone();
        for (key, expected) in [(VK_OEM_MINUS, 100), (VK_ADD, 110), (VK_1, 100)] {
            let action = e.key(key.0 as usize).unwrap();
            e.act(action)?;
            assert_eq!(e.zoom, expected);
        }
        assert_eq!(e.layout().image, initial.image);
        let button = |x| POINT {
            x: initial.px(x),
            y: initial.client.bottom - initial.px(28),
        };
        for (x, expected) in [(104, 90), (148, 100), (192, 110)] {
            let action = e.down(button(x), false)?.unwrap();
            e.act(action)?;
            assert_eq!(e.zoom, expected);
        }
        unsafe {
            MoveWindow(e.hwnd, 0, 0, 740, 540, false)?;
        }
        assert_eq!(e.layout().image.width(), 1320);
        e.wheel(cursor, -240);
        assert_eq!(e.zoom, 90);
        e.render()?;
        assert_eq!(e.image().pixels, edited);
        e.act(Action::Undo)?;
        assert!(e.doc.marks.is_empty());
        e.load(Bitmap {
            width: 1000,
            height: 700,
            ..Default::default()
        });
        assert_eq!(e.layout().image.width(), 1000);
        Ok(())
    })
}

#[test]
fn text_preview_drag_edit_and_cancel() -> Result<()> {
    with_editor(|e| unsafe {
        e.load(Bitmap {
            width: 320,
            height: 180,
            pixels: [255; 4].repeat(320 * 180),
        });
        let layout = e.layout();
        let at = |x, y| layout.screen(Point { x, y });
        e.act(Action::Tool(Tool::Text))?;
        e.down(at(20., 30.), false)?;
        SetWindowTextW(e.input, w!("미리보기"))?;
        e.preview_text()?;
        e.render()?;
        assert!(e.doc.marks.is_empty() && e.image().pixels != e.base.pixels);
        let preview = e.image().pixels.clone();
        e.finish_text(true)?;
        e.render()?;
        assert_eq!(e.image().pixels, preview);
        e.down(at(26., 38.), false)?;
        assert!(e.dragging() && !e.editing_text());
        e.up(at(66., 68.));
        assert_eq!((e.doc.marks[0].a.x, e.doc.marks[0].a.y), (60., 60.));
        e.down(at(66., 68.), true)?;
        assert!(e.editing_text());
        SetWindowTextW(e.input, w!("수정"))?;
        e.preview_text()?;
        e.finish_text(false)?;
        assert!(matches!(&e.doc.marks[0].kind, Kind::Text(s) if s=="미리보기"));
        e.down(at(66., 68.), true)?;
        SetWindowTextW(e.input, w!("완료"))?;
        e.finish_text(true)?;
        assert!(matches!(&e.doc.marks[0].kind, Kind::Text(s) if s=="완료"));
        e.act(Action::Undo)?;
        assert!(matches!(&e.doc.marks[0].kind, Kind::Text(s) if s=="미리보기"));
        Ok(())
    })
}
