//! Panel lateral junto a Discord.
//!
//! Aparece solo cuando Discord está al frente, pegado a su derecha (o por
//! dentro del borde derecho si no hay lugar), y se esconde al cambiar de app.
//! Muestra las traducciones de [`live`] y tiene una caja para responder:
//! Enter traduce al idioma de la otra persona y lo pega en Discord, sin enviar.
//!
//! Vive en el hilo principal. Regla para no reentrar: nunca se llama a Win32
//! (que puede volver a `wndproc`) con el estado `PANEL` prestado; salvo el
//! dibujo, que no envía mensajes.

use std::cell::{Cell, RefCell};
use std::{mem, ptr};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DT_CALCRECT,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_WORDBREAK, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FW_NORMAL, FW_SEMIBOLD, GetMonitorInfoW, HBRUSH, HDC, HFONT,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, PAINTSTRUCT, SRCCOPY,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_RETURN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, ES_AUTOVSCROLL, ES_MULTILINE, GWLP_WNDPROC,
    GetClientRect, GetParent, GetWindowTextLengthW, GetWindowTextW, HWND_TOPMOST, IDC_ARROW,
    LoadCursorW, MoveWindow, PostMessageW, RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SendMessageW, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
    WM_APP, WM_CHAR, WM_CTLCOLOREDIT, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WM_SETFONT, WM_SIZE, WNDCLASSW, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_VISIBLE, WS_VSCROLL,
};
use windows_sys::w;

use crate::actions::{self, Window};
use crate::live::{self, Snapshot, WM_LIVE_UPDATE};
use crate::menu::{ACCENT, BG, DIVIDER, HOVER, MUTED, TEXT, fill, font, rgb, round_rect, text};
use crate::settings;
use mycena_core::lang::language_name;

/// El hilo de respuesta terminó (`wParam` = 1 si se pegó).
const WM_REPLY_DONE: u32 = WM_APP + 11;
/// Enter en la caja de respuesta.
const WM_SUBMIT: u32 = WM_APP + 12;
/// `WM_MOUSELEAVE` (winuser.h), como en `menu`.
const WM_MOUSELEAVE: u32 = 0x02A3;

const CARD: u32 = rgb(0xFF, 0xFC, 0xF7);
const INPUT_BG: u32 = rgb(0xFF, 0xFD, 0xFA);

// Medidas en píxeles lógicos (96 DPI).
const WIDTH: i32 = 320;
const PAD: i32 = 14;
const HEADER_H: i32 = 48;
const INPUT_H: i32 = 64;
const HINT_H: i32 = 26;
const NOTICE_H: i32 = 22;
const CARD_PAD: i32 = 10;
const CARD_GAP: i32 = 8;
const AUTHOR_H: i32 = 18;
const CLOSE: i32 = 28;
/// Pestañita del panel plegado.
const TAB_W: i32 = 34;
const TAB_H: i32 = 104;

/// Botón bajo el puntero.
#[derive(Clone, Copy, PartialEq)]
enum Hover {
    None,
    Close,
    Collapse,
    Tab,
}

struct Panel {
    hwnd: HWND,
    owner: HWND,
    edit: HWND,
    snapshot: Snapshot,
    /// Posición actual, para no mover la ventana si no cambió.
    placed: Option<[i32; 4]>,
    sending: bool,
    /// Plegado a una pestañita en el borde de Discord.
    collapsed: bool,
    hover: Hover,
    tracking_leave: bool,
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
    /// Pincel y fuente de la caja de texto (se usan en WM_CTLCOLOREDIT, que
    /// puede llegar en cualquier momento: no van dentro de `PANEL`).
    static EDIT_BRUSH: Cell<HBRUSH> = const { Cell::new(ptr::null_mut()) };
    static EDIT_FONT: Cell<(HFONT, i32)> = const { Cell::new((ptr::null_mut(), 0)) };
    /// Procedimiento original del EDIT, reemplazado para capturar Enter.
    static EDIT_PROC: Cell<isize> = const { Cell::new(0) };
}

fn px(hwnd: HWND, logical: i32) -> i32 {
    // SAFETY: consulta de solo lectura; con un HWND inválido devuelve 0.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    logical * dpi / 96
}

/// Crea el panel (oculto). `owner` es la ventana de la app.
pub fn create(owner: HWND) {
    let class = w!("Mycena.Panel");
    // SAFETY: WNDCLASSW es POD; nombre estático y cursor de sistema.
    let hwnd = unsafe {
        let mut wc: WNDCLASSW = mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = GetModuleHandleW(ptr::null());
        wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        wc.lpszClassName = class;
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class,
            w!("Mycena"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            GetModuleHandleW(ptr::null()),
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        log::warn!("No se pudo crear el panel");
        return;
    }
    // SAFETY: EDIT es una clase del sistema; hijo de `hwnd`, que es válido.
    let edit = unsafe {
        CreateWindowExW(
            0,
            w!("EDIT"),
            ptr::null(),
            WS_CHILD | WS_VISIBLE | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL) as u32,
            0,
            0,
            0,
            0,
            hwnd,
            ptr::null_mut(),
            GetModuleHandleW(ptr::null()),
            ptr::null(),
        )
    };
    // SAFETY: se reemplaza el procedimiento del EDIT recién creado; el
    // original se guarda y se llama para todo lo que no sea Enter.
    unsafe {
        let old = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as isize);
        EDIT_PROC.with(|p| p.set(old));
        let brush = CreateSolidBrush(INPUT_BG);
        EDIT_BRUSH.with(|b| b.set(brush));
    }

    let corner = DWMWCP_ROUND;
    let border = DIVIDER;
    // SAFETY: punteros a valores locales del tamaño indicado; en Windows 10
    // fallan sin efectos.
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
    }

    PANEL.with(|p| {
        *p.borrow_mut() = Some(Panel {
            hwnd,
            owner,
            edit,
            snapshot: Snapshot::default(),
            placed: None,
            sending: false,
            collapsed: false,
            hover: Hover::None,
            tracking_leave: false,
        });
    });
    live::set_panel(hwnd);
}

/// El idioma de la otra persona: el del último mensaje traducido o, si no
/// hay ninguno, el destino del modo escribir.
fn reply_language(snapshot: &Snapshot) -> String {
    snapshot
        .entries
        .iter()
        .rev()
        .map(|e| e.from.as_str())
        .find(|f| !f.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let pair = settings::get().write_pair;
            pair.split_once('-').map_or("en", |(_, to)| to).to_owned()
        })
}

fn lower_name(code: &str) -> String {
    language_name(code).to_lowercase()
}

/// Rectángulo del botón cerrar, en coordenadas de cliente.
fn close_rect(hwnd: HWND, width: i32) -> RECT {
    let (size, pad) = (px(hwnd, CLOSE), px(hwnd, PAD) - px(hwnd, 6));
    let top = (px(hwnd, HEADER_H) - size) / 2;
    RECT {
        left: width - pad - size,
        top,
        right: width - pad,
        bottom: top + size,
    }
}

/// Botón plegar, a la izquierda de cerrar.
fn collapse_rect(hwnd: HWND, width: i32) -> RECT {
    let close = close_rect(hwnd, width);
    let shift = close.right - close.left + px(hwnd, 2);
    RECT {
        left: close.left - shift,
        right: close.right - shift,
        ..close
    }
}

fn is_collapsed() -> bool {
    PANEL.with(|p| p.borrow().as_ref().is_some_and(|panel| panel.collapsed))
}

/// Pliega o despliega el panel y lo vuelve a ubicar.
fn set_collapsed(hwnd: HWND, collapsed: bool) {
    let edit = PANEL.with(|p| {
        let mut p = p.borrow_mut();
        let panel = p.as_mut()?;
        panel.collapsed = collapsed;
        panel.placed = None; // fuerza a moverlo
        panel.hover = Hover::None;
        Some(panel.edit)
    });
    if let Some(edit) = edit {
        // SAFETY: `edit` es nuestro EDIT.
        unsafe { ShowWindow(edit, if collapsed { SW_HIDE } else { SW_SHOW }) };
    }
    on_update(hwnd);
}

/// Rectángulo de la caja de respuesta (el marco; el EDIT va adentro).
fn input_rect(hwnd: HWND, client: &RECT) -> RECT {
    let pad = px(hwnd, PAD);
    let bottom = client.bottom - px(hwnd, HINT_H);
    RECT {
        left: pad,
        top: bottom - px(hwnd, INPUT_H),
        right: client.right - pad,
        bottom,
    }
}

fn client_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `rect` es escribible.
    unsafe { GetClientRect(hwnd, &mut rect) };
    rect
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_LIVE_UPDATE => on_update(hwnd),
        WM_PAINT => {
            PANEL.with(|p| {
                if let Some(panel) = p.borrow().as_ref() {
                    paint(panel);
                }
            });
        }
        WM_ERASEBKGND => return 1,
        WM_SIZE => layout(hwnd),
        WM_CTLCOLOREDIT => {
            let dc = wparam as HDC;
            // SAFETY: `dc` es el DC que nos pasa el EDIT para pintarse.
            unsafe {
                SetTextColor(dc, TEXT);
                SetBkColor(dc, INPUT_BG);
            }
            return EDIT_BRUSH.with(Cell::get) as LRESULT;
        }
        WM_MOUSEMOVE => {
            let (x, y) = point(lparam);
            let width = client_rect(hwnd).right;
            let hover = if is_collapsed() {
                Hover::Tab
            } else if inside(&close_rect(hwnd, width), x, y) {
                Hover::Close
            } else if inside(&collapse_rect(hwnd, width), x, y) {
                Hover::Collapse
            } else {
                Hover::None
            };
            let (changed, track) = PANEL.with(|p| {
                let mut p = p.borrow_mut();
                let Some(panel) = p.as_mut() else {
                    return (false, false);
                };
                let track = !panel.tracking_leave;
                panel.tracking_leave = true;
                let changed = panel.hover != hover;
                panel.hover = hover;
                (changed, track)
            });
            if track {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: estructura local completa; solo pide un WM_MOUSELEAVE.
                unsafe { TrackMouseEvent(&mut t) };
            }
            if changed {
                repaint(hwnd);
            }
        }
        WM_MOUSELEAVE => {
            PANEL.with(|p| {
                if let Some(panel) = p.borrow_mut().as_mut() {
                    panel.tracking_leave = false;
                    panel.hover = Hover::None;
                }
            });
            repaint(hwnd);
        }
        WM_LBUTTONUP => {
            let (x, y) = point(lparam);
            let width = client_rect(hwnd).right;
            if is_collapsed() {
                set_collapsed(hwnd, false);
            } else if inside(&collapse_rect(hwnd, width), x, y) {
                set_collapsed(hwnd, true);
            } else if inside(&close_rect(hwnd, width), x, y) {
                let owner = PANEL.with(|p| p.borrow().as_ref().map(|panel| panel.owner));
                if let Some(owner) = owner {
                    crate::app::set_live_panel(owner, false);
                }
            }
        }
        WM_SUBMIT => submit(hwnd),
        WM_REPLY_DONE => {
            let edit = PANEL.with(|p| {
                let mut p = p.borrow_mut();
                let panel = p.as_mut()?;
                panel.sending = false;
                Some(panel.edit)
            });
            if let (Some(edit), 1) = (edit, wparam) {
                // SAFETY: `edit` es nuestro EDIT; cadena estática vacía.
                unsafe { SetWindowTextW(edit, w!("")) };
            }
            repaint(hwnd);
        }
        // SAFETY: procesamiento por defecto con los mismos argumentos.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    0
}

fn point(lparam: LPARAM) -> (i32, i32) {
    (
        (lparam & 0xFFFF) as i16 as i32,
        ((lparam >> 16) & 0xFFFF) as i16 as i32,
    )
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn repaint(hwnd: HWND) {
    // SAFETY: `hwnd` es el panel; NULL = todo el cliente.
    unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
}

/// Llegó un snapshot nuevo: se guarda y se coloca o esconde el panel.
fn on_update(hwnd: HWND) {
    let snapshot = live::snapshot();
    let target = snapshot
        .discord
        .filter(|_| live::is_enabled())
        .map(|(_, r)| placement(hwnd, r, is_collapsed()));
    let moved = PANEL.with(|p| {
        let mut p = p.borrow_mut();
        let Some(panel) = p.as_mut() else {
            return false;
        };
        panel.snapshot = snapshot;
        let moved = panel.placed != target;
        panel.placed = target;
        moved
    });
    if moved {
        match target {
            // SAFETY: `hwnd` es el panel; se muestra sin quitarle el foco a Discord.
            Some([x, y, w, h]) => unsafe {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            },
            // SAFETY: igual que arriba.
            None => unsafe {
                ShowWindow(hwnd, SW_HIDE);
            },
        }
    }
    repaint(hwnd);
}

/// `[x, y, ancho, alto]` del panel para Discord en `discord` (left, top,
/// right, bottom): a su derecha si cabe en el monitor; si no, por dentro.
fn placement(hwnd: HWND, discord: [i32; 4], collapsed: bool) -> [i32; 4] {
    let [left, top, right, bottom] = discord;
    let width = px(hwnd, WIDTH);
    let gap = px(hwnd, 6);
    let area = RECT {
        left,
        top,
        right,
        bottom,
    };
    // SAFETY: MONITORINFO es POD; se indica su tamaño antes de pedirla. Se usa
    // el monitor donde está Discord.
    let work = unsafe {
        let monitor = MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = mem::zeroed();
        info.cbSize = mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    };
    if collapsed {
        // Pestañita pegada al borde derecho de Discord (por fuera si cabe),
        // a media altura.
        let (w, h) = (px(hwnd, TAB_W), px(hwnd, TAB_H));
        let x = if right + w <= work.right {
            right
        } else {
            right.min(work.right) - w
        };
        return [x, top + (bottom - top - h) / 2, w, h];
    }
    let x = if right + gap + width <= work.right {
        right + gap
    } else {
        (right - width - gap).max(left)
    };
    let (y, h) = if right + gap + width <= work.right {
        (top, bottom - top)
    } else {
        // Por dentro: debajo de la barra de título de Discord.
        let inset = px(hwnd, 40);
        (top + inset, bottom - top - inset - gap)
    };
    [x, y, width, h.max(px(hwnd, 240))]
}

/// Ubica la caja de texto y ajusta su fuente al DPI.
fn layout(hwnd: HWND) {
    let Some(edit) = PANEL.with(|p| p.borrow().as_ref().map(|panel| panel.edit)) else {
        return;
    };
    let frame = input_rect(hwnd, &client_rect(hwnd));
    let inset = px(hwnd, 9);
    let size = px(hwnd, 14);
    let (old, old_size) = EDIT_FONT.with(Cell::get);
    // SAFETY: `edit` es nuestro EDIT; la fuente vieja se borra después de
    // reemplazarla.
    unsafe {
        if old_size != size {
            let new = font(size, FW_NORMAL as i32);
            SendMessageW(edit, WM_SETFONT, new as WPARAM, 0);
            EDIT_FONT.with(|f| f.set((new, size)));
            if !old.is_null() {
                DeleteObject(old);
            }
        }
        MoveWindow(
            edit,
            frame.left + inset,
            frame.top + inset - px(hwnd, 2),
            frame.right - frame.left - 2 * inset + px(hwnd, 4),
            frame.bottom - frame.top - 2 * inset + px(hwnd, 4),
            1,
        );
    }
}

/// Enter en la caja: traducir y pegar en Discord.
fn submit(hwnd: HWND) {
    let data = PANEL.with(|p| {
        let mut p = p.borrow_mut();
        let panel = p.as_mut()?;
        if panel.sending {
            return None;
        }
        let (discord, _) = panel.snapshot.discord?;
        let target = reply_language(&panel.snapshot);
        Some((panel.owner, panel.edit, discord, target))
    });
    let Some((owner, edit, discord, target)) = data else {
        return;
    };
    let text = window_text(edit);
    if text.trim().is_empty() {
        return;
    }
    PANEL.with(|p| {
        if let Some(panel) = p.borrow_mut().as_mut() {
            panel.sending = true;
        }
    });
    repaint(hwnd);
    actions::reply(
        Window(owner),
        Window(discord as HWND),
        target,
        text,
        Window(hwnd),
        WM_REPLY_DONE,
    );
}

fn window_text(hwnd: HWND) -> String {
    // SAFETY: búfer local con espacio para el texto y el NUL.
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let got = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buf[..got])
    }
}

/// Procedimiento del EDIT: Enter envía, Shift+Enter hace salto de línea.
extern "system" fn edit_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: GetKeyState solo consulta el teclado de este hilo.
    let shift = unsafe { GetKeyState(i32::from(VK_SHIFT)) } < 0;
    let enter = (msg == WM_KEYDOWN && wparam == usize::from(VK_RETURN))
        || (msg == WM_CHAR && wparam == 0x0D);
    if enter && !shift {
        if msg == WM_KEYDOWN {
            // SAFETY: solo encola un mensaje al panel (el padre).
            unsafe { PostMessageW(GetParent(hwnd), WM_SUBMIT, 0, 0) };
        }
        return 0; // sin salto de línea ni pitido
    }
    let old = EDIT_PROC.with(Cell::get);
    // SAFETY: `old` es el procedimiento original del EDIT, guardado al
    // reemplazarlo; se transmuta de vuelta al tipo de puntero que era.
    unsafe {
        let proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
            mem::transmute(old);
        CallWindowProcW(Some(proc), hwnd, msg, wparam, lparam)
    }
}

fn paint(panel: &Panel) {
    let hwnd = panel.hwnd;
    let p = |v| px(hwnd, v);
    // SAFETY: todo se dibuja en un DC de memoria creado y liberado aquí; los
    // objetos GDI se borran después de deseleccionarlos.
    unsafe {
        let mut ps: PAINTSTRUCT = mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        let client = client_rect(hwnd);
        let (w, h) = (client.right, client.bottom);
        let dc = CreateCompatibleDC(hdc);
        let bitmap = CreateCompatibleBitmap(hdc, w, h);
        let old_bitmap = SelectObject(dc, bitmap);
        fill(dc, &client, BG);
        SetBkMode(dc, TRANSPARENT as i32);

        let regular = font(p(14), FW_NORMAL as i32);
        let bold = font(p(15), FW_SEMIBOLD as i32);
        let small = font(p(12), FW_SEMIBOLD as i32);
        let old_font = SelectObject(dc, regular);
        let pad = p(PAD);

        if panel.collapsed {
            paint_tab(dc, panel, &client, bold, small);
            BitBlt(hdc, 0, 0, w, h, dc, 0, 0, SRCCOPY);
            SelectObject(dc, old_font);
            SelectObject(dc, old_bitmap);
            DeleteObject(regular);
            DeleteObject(bold);
            DeleteObject(small);
            DeleteObject(bitmap);
            DeleteDC(dc);
            EndPaint(hwnd, &ps);
            return;
        }

        // Encabezado: nombre, estado y cerrar.
        let header = RECT {
            left: pad,
            top: 0,
            right: w - pad,
            bottom: p(HEADER_H),
        };
        SelectObject(dc, bold);
        text(dc, "Mycena", header, TEXT, DT_LEFT);
        let title_w = crate::menu::text_width(dc, "Mycena");
        SelectObject(dc, small);
        let status = RECT {
            left: header.left + title_w + p(8),
            ..header
        };
        text(dc, "● en vivo", status, ACCENT, DT_LEFT);
        let close = close_rect(hwnd, w);
        let collapse = collapse_rect(hwnd, w);
        for (rect, glyph, which) in [(close, "✕", Hover::Close), (collapse, "›", Hover::Collapse)]
        {
            let on = panel.hover == which;
            if on {
                round_rect(dc, &rect, p(8), HOVER);
            }
            SelectObject(
                dc,
                if which == Hover::Collapse {
                    bold
                } else {
                    regular
                },
            );
            text(dc, glyph, rect, if on { TEXT } else { MUTED }, DT_CENTER);
        }
        SelectObject(dc, regular);
        let line = RECT {
            left: pad,
            top: p(HEADER_H) - 1,
            right: w - pad,
            bottom: p(HEADER_H),
        };
        fill(dc, &line, DIVIDER);

        // Pie: caja de respuesta y pista.
        let input = input_rect(hwnd, &client);
        round_rect(dc, &input, p(10), DIVIDER);
        let inner = RECT {
            left: input.left + 1,
            top: input.top + 1,
            right: input.right - 1,
            bottom: input.bottom - 1,
        };
        round_rect(dc, &inner, p(9), INPUT_BG);
        let target = lower_name(&reply_language(&panel.snapshot));
        let hint = if panel.sending {
            "Traduciendo y pegando en Discord…".to_owned()
        } else {
            format!("Enter: traducir al {target} y pegar")
        };
        let hint_rect = RECT {
            left: pad,
            top: input.bottom,
            right: w - pad,
            bottom: h,
        };
        SelectObject(dc, small);
        text(dc, &hint, hint_rect, MUTED, DT_LEFT);
        text(dc, "Shift+Enter: línea", hint_rect, DIVIDER_TEXT, DT_RIGHT);

        // Aviso (paquete faltante, error del motor).
        let mut list_bottom = input.top - p(CARD_GAP);
        if let Some(notice) = &panel.snapshot.notice {
            let r = RECT {
                left: pad,
                top: list_bottom - p(NOTICE_H),
                right: w - pad,
                bottom: list_bottom,
            };
            text(dc, notice, r, ACCENT, DT_LEFT);
            list_bottom = r.top;
        }

        // Traducciones, de abajo (lo más reciente) hacia arriba.
        let list_top = p(HEADER_H) + p(CARD_GAP);
        let entries = &panel.snapshot.entries;
        if entries.is_empty() {
            let message = if panel.snapshot.ready {
                "Los mensajes en otro idioma aparecerán aquí, ya traducidos."
            } else {
                "Leyendo el chat…"
            };
            SelectObject(dc, regular);
            let area = RECT {
                left: pad + p(16),
                top: list_top,
                right: w - pad - p(16),
                bottom: list_bottom,
            };
            let height = measure(dc, message, area.right - area.left);
            let mid = (area.top + area.bottom) / 2;
            let r = RECT {
                top: mid - height / 2,
                bottom: mid + height / 2 + 1,
                ..area
            };
            wrapped(dc, message, r, MUTED, DT_CENTER);
        } else {
            let mut y = list_bottom;
            let text_w = w - 2 * pad - 2 * p(CARD_PAD);
            for entry in entries.iter().rev() {
                SelectObject(dc, regular);
                let body_h = measure(dc, &entry.text, text_w);
                let card_h = p(CARD_PAD) * 2 + p(AUTHOR_H) + body_h;
                let top = y - card_h;
                if top < list_top {
                    break;
                }
                let card = RECT {
                    left: pad,
                    top,
                    right: w - pad,
                    bottom: y,
                };
                round_rect(dc, &card, p(10), CARD);
                let author = RECT {
                    left: card.left + p(CARD_PAD),
                    top: card.top + p(CARD_PAD),
                    right: card.right - p(CARD_PAD),
                    bottom: card.top + p(CARD_PAD) + p(AUTHOR_H),
                };
                SelectObject(dc, small);
                let who = if entry.from.is_empty() {
                    entry.author.clone()
                } else {
                    format!("{} · {}", entry.author, lower_name(&entry.from))
                };
                text(dc, &who, author, MUTED, DT_LEFT);
                SelectObject(dc, regular);
                let body = RECT {
                    top: author.bottom,
                    bottom: card.bottom - p(CARD_PAD),
                    ..author
                };
                wrapped(dc, &entry.text, body, TEXT, DT_LEFT);
                y = top - p(CARD_GAP);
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
        EndPaint(hwnd, &ps);
    }
}

/// Panel plegado: flecha para abrir y cuántas traducciones hay.
fn paint_tab(dc: HDC, panel: &Panel, client: &RECT, bold: HFONT, small: HFONT) {
    let hwnd = panel.hwnd;
    let p = |v| px(hwnd, v);
    if panel.hover == Hover::Tab {
        fill(dc, client, HOVER);
    }
    let arrow = RECT {
        bottom: client.top + p(44),
        ..*client
    };
    // SAFETY: `dc` es el DC de memoria de `paint`, con fuentes válidas.
    unsafe { SelectObject(dc, bold) };
    text(dc, "‹", arrow, TEXT, DT_CENTER);
    let count = panel.snapshot.entries.len();
    if count > 0 {
        let label = if count > 99 {
            "99+".to_owned()
        } else {
            count.to_string()
        };
        // SAFETY: igual que arriba.
        unsafe { SelectObject(dc, small) };
        let size = p(22);
        let mid = (client.left + client.right) / 2;
        let badge = RECT {
            left: mid - size / 2,
            top: arrow.bottom,
            right: mid - size / 2 + size,
            bottom: arrow.bottom + size,
        };
        round_rect(dc, &badge, size, ACCENT);
        text(dc, &label, badge, BG, DT_CENTER);
    }
}

/// Texto secundario más tenue que `MUTED`.
const DIVIDER_TEXT: u32 = rgb(0xB5, 0xA5, 0x92);

/// Alto que ocupa `s` con saltos de línea en `width` píxeles.
fn measure(dc: HDC, s: &str, width: i32) -> i32 {
    let wide: Vec<u16> = s.encode_utf16().collect();
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: 0,
    };
    // SAFETY: `dc` es válido y `wide` vive durante la llamada (largo exacto).
    unsafe {
        DrawTextW(
            dc,
            wide.as_ptr(),
            wide.len() as i32,
            &mut rect,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
    }
    rect.bottom
}

fn wrapped(dc: HDC, s: &str, mut rect: RECT, color: u32, align: u32) {
    let wide: Vec<u16> = s.encode_utf16().collect();
    // SAFETY: igual que en `measure`.
    unsafe {
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            wide.as_ptr(),
            wide.len() as i32,
            &mut rect,
            align | DT_WORDBREAK | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    }
}
