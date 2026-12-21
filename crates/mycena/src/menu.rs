//! Menú propio de Mycena: una ventana emergente dibujada con GDI, con la
//! paleta del ícono, en lugar del menú estándar de Windows.
//!
//! Vive en el hilo principal (el de la ventana de la app) y se cierra al
//! perder el foco, con Esc o al elegir una acción. Los idiomas y los
//! interruptores se cambian sin cerrarlo.

use std::cell::RefCell;
use std::{mem, ptr};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS,
    DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, Ellipse,
    EndPaint, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, FillRect, GetMonitorInfoW, GetStockObject,
    GetTextExtentPoint32W, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, NULL_PEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT, RoundRect, SRCCOPY, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_SPACE, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_DROPSHADOW, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, IDC_ARROW,
    LoadCursorW, RegisterClassW, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow,
    SetWindowPos, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_sys::w;

use crate::wstr;
use mycena_core::lang::pair_label;

/// Lo que el menú necesita saber para mostrar las opciones actuales.
pub struct MenuState {
    pub installed: Vec<String>,
    pub write_pair: String,
    pub paused: bool,
    pub autostart: bool,
    pub live_panel: bool,
}

#[derive(Clone)]
pub enum MenuCommand {
    WritePair(String),
    /// Invierte el sentido: escribir pasa a ser el par contrario y leer, el
    /// que se escribía.
    SwapLanguages,
    TogglePause,
    ToggleLivePanel,
    ToggleAutostart,
    OpenModels,
    OpenLog,
    Exit,
}

// Paleta (la del ícono). COLORREF es 0x00BBGGRR.
pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}
pub(crate) const BG: u32 = rgb(0xF6, 0xEF, 0xE4);
pub(crate) const HOVER: u32 = rgb(0xEC, 0xE0, 0xCE);
pub(crate) const DIVIDER: u32 = rgb(0xE3, 0xD6, 0xC3);
pub(crate) const TEXT: u32 = rgb(0x3B, 0x2F, 0x25);
pub(crate) const MUTED: u32 = rgb(0x8C, 0x7A, 0x66);
pub(crate) const ACCENT: u32 = rgb(0xB0, 0x78, 0x3E);
const TOGGLE_OFF: u32 = rgb(0xD3, 0xC4, 0xAF);

/// `WM_MOUSELEAVE` (winuser.h). windows-sys lo ubica en `Win32_UI_Controls`;
/// se define aquí para no sumar esa feature por una constante.
const WM_MOUSELEAVE: u32 = 0x02A3;

// Medidas en píxeles lógicos (96 DPI); se escalan con el DPI del monitor.
const WIDTH: i32 = 300;
const PAD: i32 = 6;
const HEADER_H: i32 = 44;
const ROW_H: i32 = 34;
const DIVIDER_H: i32 = 9;
const SHORTCUT_H: i32 = 28;
const RADIUS: i32 = 8;
const TEXT_X: i32 = 12;

enum Kind {
    /// Cambia un valor; el menú sigue abierto.
    Cycle(String),
    /// Interruptor; el menú sigue abierto.
    Toggle(bool),
    /// Abre algo o sale; el menú se cierra.
    Action,
    /// Solo informa un atajo de teclado; no se puede pulsar.
    Shortcut(&'static str),
}

enum Row {
    Header {
        paused: bool,
    },
    Divider,
    Item {
        label: &'static str,
        kind: Kind,
        command: Option<MenuCommand>,
    },
}

impl Row {
    fn height(&self) -> i32 {
        match self {
            Row::Header { .. } => HEADER_H,
            Row::Divider => DIVIDER_H,
            Row::Item {
                kind: Kind::Shortcut(_),
                ..
            } => SHORTCUT_H,
            Row::Item { .. } => ROW_H,
        }
    }

    fn is_clickable(&self) -> bool {
        matches!(
            self,
            Row::Item {
                command: Some(_),
                ..
            }
        )
    }
}

fn rows(state: &MenuState) -> Vec<Row> {
    let next = |current: &str| -> Option<String> {
        let i = state.installed.iter().position(|p| p == current);
        let next = i.map_or(0, |i| (i + 1) % state.installed.len());
        state.installed.get(next).filter(|p| *p != current).cloned()
    };
    // Una sola fila de idiomas: si está el par contrario, un clic invierte el
    // sentido; si no, pasa al siguiente par instalado.
    let reversed = reverse(&state.write_pair);
    let can_swap = state.installed.contains(&reversed);
    let (value, command) = if state.installed.is_empty() {
        ("Sin paquetes".to_owned(), None)
    } else if can_swap {
        (
            format!("{}  ⇄", pair_label(&state.write_pair)),
            Some(MenuCommand::SwapLanguages),
        )
    } else {
        (
            pair_label(&state.write_pair),
            next(&state.write_pair).map(MenuCommand::WritePair),
        )
    };
    let shortcut = |label, keys| Row::Item {
        label,
        kind: Kind::Shortcut(keys),
        command: None,
    };
    vec![
        Row::Header {
            paused: state.paused,
        },
        Row::Item {
            label: "Panel junto a Discord",
            kind: Kind::Toggle(state.live_panel),
            command: Some(MenuCommand::ToggleLivePanel),
        },
        Row::Item {
            label: "Idiomas",
            kind: Kind::Cycle(value),
            command,
        },
        Row::Divider,
        shortcut("Traducir lo que escribo", "Ctrl Alt T"),
        shortcut("Traducir lo seleccionado", "Ctrl Alt R"),
        shortcut("Cambiar idioma", "Ctrl Alt L"),
        shortcut("Deshacer", "Ctrl Alt Z"),
        Row::Divider,
        Row::Item {
            label: "Pausar atajos",
            kind: Kind::Toggle(state.paused),
            command: Some(MenuCommand::TogglePause),
        },
        Row::Item {
            label: "Iniciar con Windows",
            kind: Kind::Toggle(state.autostart),
            command: Some(MenuCommand::ToggleAutostart),
        },
        Row::Divider,
        Row::Item {
            label: "Carpeta de idiomas",
            kind: Kind::Action,
            command: Some(MenuCommand::OpenModels),
        },
        Row::Item {
            label: "Registro",
            kind: Kind::Action,
            command: Some(MenuCommand::OpenLog),
        },
        Row::Item {
            label: "Salir",
            kind: Kind::Action,
            command: Some(MenuCommand::Exit),
        },
    ]
}

/// `"es-en"` → `"en-es"`.
pub fn reverse(pair: &str) -> String {
    match pair.split_once('-') {
        Some((from, to)) => format!("{to}-{from}"),
        None => pair.to_owned(),
    }
}

struct Menu {
    hwnd: HWND,
    owner: HWND,
    rows: Vec<Row>,
    hover: Option<usize>,
    dpi: i32,
    tracking_leave: bool,
}

impl Menu {
    fn px(&self, logical: i32) -> i32 {
        logical * self.dpi / 96
    }

    fn height(&self) -> i32 {
        self.px(PAD * 2 + self.rows.iter().map(Row::height).sum::<i32>())
    }

    /// Rectángulo de cada fila en coordenadas de cliente.
    fn row_rects(&self) -> Vec<RECT> {
        let mut y = self.px(PAD);
        self.rows
            .iter()
            .map(|row| {
                let h = self.px(row.height());
                let rect = RECT {
                    left: self.px(PAD),
                    top: y,
                    right: self.px(WIDTH - PAD),
                    bottom: y + h,
                };
                y += h;
                rect
            })
            .collect()
    }

    fn hit(&self, y: i32) -> Option<usize> {
        self.row_rects()
            .iter()
            .position(|r| y >= r.top && y < r.bottom)
            .filter(|&i| self.rows[i].is_clickable())
    }

    fn step_hover(&mut self, down: bool) {
        let n = self.rows.len();
        let mut i = self.hover.unwrap_or(if down { n - 1 } else { 0 });
        for _ in 0..n {
            i = if down { (i + 1) % n } else { (i + n - 1) % n };
            if self.rows[i].is_clickable() {
                self.hover = Some(i);
                return;
            }
        }
    }
}

thread_local! {
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
}

/// Muestra el menú junto al punto `(x, y)` (el ícono de la bandeja).
pub fn show(owner: HWND, x: i32, y: i32) {
    close();
    let Some(class) = register_class() else {
        return;
    };
    // SAFETY: clase registrada por este módulo; ventana emergente sin padre
    // (no debe moverse con la ventana oculta de la app). Se crea invisible y se
    // posiciona antes de mostrarla.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class,
            w!("Mycena"),
            WS_POPUP,
            x,
            y,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            GetModuleHandleW(ptr::null()),
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        log::warn!("No se pudo crear el menú");
        return;
    }
    // Creada en el punto del ícono, la ventana ya tiene el DPI de ese monitor.
    // SAFETY: `hwnd` es válido.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    let menu = Menu {
        hwnd,
        owner,
        rows: rows(&crate::app::menu_state()),
        hover: None,
        dpi,
        tracking_leave: false,
    };
    let (w, h) = (menu.px(WIDTH), menu.height());
    let (left, top) = place(x, y, w, h, menu.px(8));
    MENU.with(|m| *m.borrow_mut() = Some(menu));

    // Windows 11: esquinas redondeadas y borde del color del fondo. En
    // Windows 10 estas llamadas fallan sin efectos y queda rectangular.
    let corner = DWMWCP_ROUND;
    let border = DIVIDER;
    // SAFETY: punteros a valores locales del tamaño indicado; `hwnd` es válido.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            ptr::from_ref(&corner).cast(),
            mem::size_of_val(&corner) as u32,
        );
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            ptr::from_ref(&border).cast(),
            mem::size_of_val(&border) as u32,
        );
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            left,
            top,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        ShowWindow(hwnd, SW_SHOW);
        // Con el foco: así se cierra al hacer clic afuera (pierde la activación).
        SetForegroundWindow(hwnd);
    }
}

/// Cierra el menú si está abierto.
pub fn close() {
    let hwnd = MENU.with(|m| m.borrow().as_ref().map(|menu| menu.hwnd));
    if let Some(hwnd) = hwnd {
        // SAFETY: ventana nuestra y viva (se quita del estado en WM_DESTROY).
        // No hay préstamos de MENU activos: DestroyWindow reentra en `wndproc`.
        unsafe { DestroyWindow(hwnd) };
    }
}

/// Posición del menú: sobre el ícono (o debajo, si la barra está arriba),
/// siempre dentro del área de trabajo del monitor.
fn place(x: i32, y: i32, w: i32, h: i32, gap: i32) -> (i32, i32) {
    // SAFETY: MONITORINFO es POD; se indica su tamaño antes de pedirla.
    let work = unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = mem::zeroed();
        info.cbSize = mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return (x - w / 2, y - h - gap);
        }
        info.rcWork
    };
    let left = (x - w / 2).clamp(work.left + gap, (work.right - w - gap).max(work.left));
    let top = if y - h - gap >= work.top {
        y - h - gap
    } else {
        y + gap
    };
    (left, top.clamp(work.top, (work.bottom - h).max(work.top)))
}

fn register_class() -> Option<*const u16> {
    let name = w!("Mycena.Menu");
    thread_local!(static REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if REGISTERED.with(|r| r.get()) {
        return Some(name);
    }
    // SAFETY: WNDCLASSW es POD (todo en cero es válido); nombre estático y
    // cursor de sistema compartido.
    let ok = unsafe {
        let mut class: WNDCLASSW = mem::zeroed();
        class.style = CS_DROPSHADOW;
        class.lpfnWndProc = Some(wndproc);
        class.hInstance = GetModuleHandleW(ptr::null());
        class.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        class.lpszClassName = name;
        RegisterClassW(&class) != 0
    };
    REGISTERED.with(|r| r.set(ok));
    ok.then_some(name)
}

/// Qué hacer después de soltar el préstamo de `MENU` (las acciones pueden
/// reentrar en `wndproc`).
enum After {
    Nothing,
    Repaint,
    Close,
    Run(HWND, MenuCommand, bool),
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let after = match msg {
        WM_PAINT => {
            MENU.with(|m| {
                if let Some(menu) = m.borrow().as_ref() {
                    paint(menu);
                }
            });
            return 0;
        }
        WM_ERASEBKGND => return 1, // se pinta todo en WM_PAINT: sin parpadeo
        WM_MOUSEMOVE => with_menu(|menu| {
            if !menu.tracking_leave {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: menu.hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: estructura local completa; solo pide un WM_MOUSELEAVE.
                menu.tracking_leave = unsafe { TrackMouseEvent(&mut track) } != 0;
            }
            let hover = menu.hit(((lparam >> 16) & 0xFFFF) as i16 as i32);
            if hover == menu.hover {
                After::Nothing
            } else {
                menu.hover = hover;
                After::Repaint
            }
        }),
        WM_MOUSELEAVE => with_menu(|menu| {
            menu.tracking_leave = false;
            menu.hover = None;
            After::Repaint
        }),
        WM_LBUTTONUP => with_menu(|menu| {
            let i = menu.hit(((lparam >> 16) & 0xFFFF) as i16 as i32);
            activate(menu, i)
        }),
        WM_KEYDOWN => with_menu(|menu| match wparam as u16 {
            VK_ESCAPE => After::Close,
            VK_DOWN | VK_UP => {
                menu.step_hover(wparam as u16 == VK_DOWN);
                After::Repaint
            }
            VK_RETURN | VK_SPACE => activate(menu, menu.hover),
            _ => After::Nothing,
        }),
        WM_ACTIVATE if (wparam & 0xFFFF) as u32 == WA_INACTIVE => After::Close,
        WM_DESTROY => {
            MENU.with(|m| m.borrow_mut().take());
            return 0;
        }
        // SAFETY: procesamiento por defecto con los mismos argumentos.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    };

    match after {
        After::Nothing => {}
        // SAFETY: `hwnd` es esta ventana; NULL = invalidar todo el cliente.
        After::Repaint => unsafe {
            InvalidateRect(hwnd, ptr::null(), 0);
        },
        After::Close => close(),
        After::Run(owner, command, keep_open) => {
            if keep_open {
                crate::app::on_menu(owner, command);
                let state = crate::app::menu_state();
                with_menu(|menu| {
                    menu.rows = rows(&state);
                    After::Nothing
                });
                // SAFETY: igual que arriba.
                unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
            } else {
                close();
                crate::app::on_menu(owner, command);
            }
        }
    }
    0
}

fn with_menu(f: impl FnOnce(&mut Menu) -> After) -> After {
    MENU.with(|m| m.borrow_mut().as_mut().map_or(After::Nothing, f))
}

fn activate(menu: &Menu, index: Option<usize>) -> After {
    match index.and_then(|i| menu.rows.get(i)) {
        Some(Row::Item {
            kind,
            command: Some(command),
            ..
        }) => After::Run(menu.owner, command.clone(), !matches!(kind, Kind::Action)),
        _ => After::Nothing,
    }
}

fn paint(menu: &Menu) {
    // SAFETY: todo el dibujo ocurre sobre un DC de memoria creado y liberado
    // aquí mismo; los objetos GDI creados se borran después de deseleccionarlos.
    unsafe {
        let mut ps: PAINTSTRUCT = mem::zeroed();
        let hdc = BeginPaint(menu.hwnd, &mut ps);
        let mut client: RECT = mem::zeroed();
        GetClientRect(menu.hwnd, &mut client);
        let (w, h) = (client.right, client.bottom);

        // Doble buffer: se dibuja fuera de pantalla y se copia de una vez.
        let dc = CreateCompatibleDC(hdc);
        let bitmap = CreateCompatibleBitmap(hdc, w, h);
        let old_bitmap = SelectObject(dc, bitmap);
        fill(dc, &client, BG);
        SetBkMode(dc, TRANSPARENT as i32);

        let regular = font(menu.px(14), FW_NORMAL as i32);
        let bold = font(menu.px(15), FW_SEMIBOLD as i32);
        let small = font(menu.px(12), FW_SEMIBOLD as i32);
        let old_font = SelectObject(dc, regular);
        let paused_shortcuts = &menu
            .rows
            .iter()
            .any(|r| matches!(r, Row::Header { paused: true }));

        for (i, (row, rect)) in menu.rows.iter().zip(menu.row_rects()).enumerate() {
            let text_rect = RECT {
                left: rect.left + menu.px(TEXT_X),
                right: rect.right - menu.px(TEXT_X),
                ..rect
            };
            match row {
                Row::Header { paused } => {
                    SelectObject(dc, bold);
                    text(dc, "Mycena", text_rect, TEXT, DT_LEFT);
                    SelectObject(dc, regular);
                    let (status, color) = if *paused {
                        ("En pausa", MUTED)
                    } else {
                        ("Activo", ACCENT)
                    };
                    text(dc, status, text_rect, color, DT_RIGHT);
                }
                Row::Divider => {
                    let mid = (rect.top + rect.bottom) / 2;
                    let line = RECT {
                        top: mid,
                        bottom: mid + menu.px(1).max(1),
                        ..text_rect
                    };
                    fill(dc, &line, DIVIDER);
                }
                Row::Item {
                    label,
                    kind,
                    command,
                } => {
                    if menu.hover == Some(i) {
                        round_rect(dc, &rect, menu.px(RADIUS), HOVER);
                    }
                    let label_color = match kind {
                        Kind::Shortcut(_) if *paused_shortcuts => MUTED,
                        Kind::Shortcut(_) => TEXT,
                        _ if command.is_some() => TEXT,
                        _ => MUTED,
                    };
                    text(dc, label, text_rect, label_color, DT_LEFT);
                    match kind {
                        Kind::Cycle(value) => {
                            let color = if command.is_some() { ACCENT } else { MUTED };
                            text(dc, value, text_rect, color, DT_RIGHT);
                        }
                        Kind::Shortcut(keys) => {
                            SelectObject(dc, small);
                            keycaps(dc, menu, &text_rect, keys);
                            SelectObject(dc, regular);
                        }
                        Kind::Toggle(on) => toggle(dc, menu, &text_rect, *on),
                        Kind::Action => {}
                    }
                }
            }
        }

        BitBlt(hdc, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        DeleteObject(regular);
        DeleteObject(bold);
        DeleteObject(small);
        DeleteObject(bitmap);
        DeleteDC(dc);
        EndPaint(menu.hwnd, &ps);
    }
}

/// Teclas de un atajo como pequeñas píldoras alineadas a la derecha.
fn keycaps(dc: HDC, menu: &Menu, area: &RECT, keys: &str) {
    let (h, gap, pad) = (menu.px(18), menu.px(4), menu.px(6));
    let mid = (area.top + area.bottom) / 2;
    let mut right = area.right;
    for key in keys.split(' ').rev() {
        let w = text_width(dc, key) + 2 * pad;
        let cap = RECT {
            left: right - w,
            top: mid - h / 2,
            right,
            bottom: mid - h / 2 + h,
        };
        round_rect(dc, &cap, menu.px(6), DIVIDER);
        text(dc, key, cap, MUTED, DT_CENTER);
        right = cap.left - gap;
    }
}

pub(crate) fn text_width(dc: HDC, s: &str) -> i32 {
    let wide: Vec<u16> = s.encode_utf16().collect();
    let mut size = SIZE { cx: 0, cy: 0 };
    // SAFETY: `dc` es válido, `wide` vive durante la llamada y `size` es local.
    unsafe { GetTextExtentPoint32W(dc, wide.as_ptr(), wide.len() as i32, &mut size) };
    size.cx
}

/// Interruptor tipo píldora alineado a la derecha.
fn toggle(dc: HDC, menu: &Menu, area: &RECT, on: bool) {
    let (tw, th) = (menu.px(32), menu.px(18));
    let mid = (area.top + area.bottom) / 2;
    let pill = RECT {
        left: area.right - tw,
        top: mid - th / 2,
        right: area.right,
        bottom: mid - th / 2 + th,
    };
    round_rect(dc, &pill, th, if on { ACCENT } else { TOGGLE_OFF });
    let inset = menu.px(3);
    let knob = th - 2 * inset;
    let left = if on {
        pill.right - inset - knob
    } else {
        pill.left + inset
    };
    let knob_color = if on { BG } else { MUTED };
    // SAFETY: `dc` es válido; el pincel se crea, se usa y se borra aquí.
    unsafe {
        let brush = CreateSolidBrush(knob_color);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        Ellipse(
            dc,
            left,
            pill.top + inset,
            left + knob + 1,
            pill.top + inset + knob + 1,
        );
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(brush);
    }
}

pub(crate) fn fill(dc: HDC, rect: &RECT, color: u32) {
    // SAFETY: `dc` es válido; el pincel se crea, se usa y se borra aquí.
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, rect, brush);
        DeleteObject(brush);
    }
}

pub(crate) fn round_rect(dc: HDC, rect: &RECT, radius: i32, color: u32) {
    // SAFETY: `dc` es válido; el pincel se crea, se usa y se borra aquí, y el
    // lápiz nulo es un objeto de stock que no se borra.
    unsafe {
        let brush = CreateSolidBrush(color);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        // Con lápiz nulo el relleno no incluye el borde derecho/inferior: +1.
        RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right + 1,
            rect.bottom + 1,
            radius,
            radius,
        );
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(brush);
    }
}

pub(crate) fn text(dc: HDC, s: &str, mut rect: RECT, color: u32, align: u32) {
    let wide: Vec<u16> = s.encode_utf16().collect();
    // SAFETY: `dc` es válido y `wide` vive durante la llamada; se pasa su largo
    // exacto, así que no necesita NUL.
    unsafe {
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            wide.as_ptr(),
            wide.len() as i32,
            &mut rect,
            align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

pub(crate) fn font(px: i32, weight: i32) -> HFONT {
    let face = wstr::to_wide("Segoe UI");
    // SAFETY: `face` es UTF-16 con NUL; el resto son constantes. El llamador
    // borra la fuente con DeleteObject.
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            OUT_DEFAULT_PRECIS.into(),
            CLIP_DEFAULT_PRECIS.into(),
            CLEARTYPE_QUALITY.into(),
            FF_DONTCARE as u32,
            face.as_ptr(),
        )
    }
}
