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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Capture,
    Settings,
    Copy,
    Save,
    Undo,
    Redo,
    Delete,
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
        })
    }

    pub fn load(&mut self, base: Bitmap) {
        self.base = base;
        self.output = Bitmap::default();
        self.doc = Document::default();
        self.dirty = false;
        self.notice = "";
        self.tool = Tool::Arrow;
        self.hover = None;
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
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

    fn notify(&mut self, message: &'static str) {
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
            Action::Capture | Action::Settings => unreachable!(),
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
        if unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 {
            return match key as u8 {
                key if key == VK_OEM_COMMA.0 as u8 => Some(Action::Settings),
                b'N' => Some(Action::Capture),
                b'C' => Some(Action::Copy),
                b'S' => Some(Action::Save),
                b'Z' if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 => Some(Action::Redo),
                b'Z' => Some(Action::Undo),
                b'Y' => Some(Action::Redo),
                _ => None,
            };
        }
        match key as u8 {
            b'V' => Some(Action::Tool(Tool::Select)),
            b'A' => Some(Action::Tool(Tool::Arrow)),
            b'L' => Some(Action::Tool(Tool::Line)),
            b'R' => Some(Action::Tool(Tool::Rect)),
            b'O' => Some(Action::Tool(Tool::Oval)),
            b'T' => Some(Action::Tool(Tool::Text)),
            0x2e => Some(Action::Delete),
            _ => None,
        }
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
        let l = Layout::new(self.hwnd, &self.base);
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
        let l = Layout::new(self.hwnd, &self.base);
        let had_text = self.editing_text();
        let button = l.action(p, had_text);
        if matches!(button, Some(Action::FinishText(_))) {
            return Ok(button);
        }
        self.finish_text(true)?;
        if button.is_some() || !l.image.contains(p) {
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
                Tool::Select => return Ok(None),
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
        let l = Layout::new(self.hwnd, &self.base);
        let Some(d) = &mut self.drag else {
            let hover = l.action(p, self.editing_text());
            if self.hover != hover {
                self.hover = hover;
                refresh(self.hwnd);
            }
            let cursor = if hover.is_some() {
                IDC_HAND
            } else if !l.image.contains(p) {
                IDC_ARROW
            } else if self
                .doc
                .pick(l.source(p), l.px(6) as f32 / l.scale)
                .is_some()
            {
                IDC_SIZEALL
            } else {
                match self.tool {
                    Tool::Select => IDC_ARROW,
                    Tool::Text => IDC_IBEAM,
                    _ => IDC_CROSS,
                }
            };
            ui::cursor(cursor);
            return;
        };
        let end = l.source(p);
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
        if self.dragging() {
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

#[test]
fn text_preview_drag_edit_and_cancel() -> Result<()> {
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
        let mut e = Editor::new(window)?;
        e.load(Bitmap {
            width: 320,
            height: 180,
            pixels: [255; 4].repeat(320 * 180),
        });
        let layout = Layout::new(window, &e.base);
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
        DestroyWindow(window)?;
        drop(e);
        CoUninitialize();
    }
    Ok(())
}
