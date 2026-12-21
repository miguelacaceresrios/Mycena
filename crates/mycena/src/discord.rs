//! Lectura de los mensajes visibles de Discord con UI Automation, la API de
//! accesibilidad de Windows (la misma que usan los lectores de pantalla).
//!
//! Discord (Chromium) expone cada mensaje como un `ListItem` con id
//! `chat-messages-<canal>-<mensaje>`; dentro, el autor está en
//! `message-username-<id>` y el texto en `message-content-<id>`. Se pide todo
//! en una sola llamada entre procesos (caché de subárbol) y se recorre aquí.
//!
//! Debe usarse desde un hilo con COM inicializado en modo multihilo (MTA).

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition,
    IUIAutomationElement, TreeScope_Descendants, TreeScope_Subtree, UIA_AutomationIdPropertyId,
    UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId, UIA_ClassNamePropertyId,
    UIA_ControlTypePropertyId, UIA_HyperlinkControlTypeId, UIA_ListItemControlTypeId,
    UIA_NamePropertyId, UIA_TextControlTypeId,
};
use windows::core::Result;

/// Un mensaje visible en el chat.
#[derive(Clone, Debug)]
pub struct Message {
    /// Id del mensaje en Discord: estable aunque se haga scroll.
    pub id: String,
    pub author: String,
    pub text: String,
}

pub struct Reader {
    uia: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    list_items: IUIAutomationCondition,
}

impl Reader {
    pub fn new() -> Result<Self> {
        // SAFETY: llamadas COM sobre objetos recién creados; el llamador ya
        // inicializó COM en este hilo (ver `live`).
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let cache = uia.CreateCacheRequest()?;
            for property in [
                UIA_AutomationIdPropertyId,
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_ClassNamePropertyId,
                UIA_BoundingRectanglePropertyId,
            ] {
                cache.AddProperty(property)?;
            }
            // El elemento y todo lo que tiene debajo, en la misma llamada.
            cache.SetTreeScope(TreeScope_Subtree)?;
            // Vista cruda: la de control (la predeterminada) omite los
            // contenedores sin nombre, como `message-content-*`.
            cache.SetTreeFilter(&uia.RawViewCondition()?)?;
            let list_items = uia.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &int_variant(UIA_ListItemControlTypeId.0),
            )?;
            Ok(Self {
                uia,
                cache,
                list_items,
            })
        }
    }

    /// Resumen sin contenido para diagnosticar: cuántos `ListItem` hay y con
    /// qué prefijos de id.
    pub fn diagnose(&self, hwnd: isize) -> Result<String> {
        // SAFETY: igual que en `read`.
        unsafe {
            let root = self.uia.ElementFromHandle(HWND(hwnd as *mut _))?;
            let items =
                root.FindAllBuildCache(TreeScope_Descendants, &self.list_items, &self.cache)?;
            let mut prefixes = std::collections::BTreeMap::<String, usize>::new();
            for i in 0..items.Length()? {
                let id = string(&items.GetElement(i)?.CachedAutomationId()?);
                let prefix: String = id.chars().take_while(|c| !c.is_ascii_digit()).collect();
                *prefixes.entry(prefix).or_default() += 1;
            }
            let window = root.CurrentBoundingRectangle()?;
            let mut detail = format!("ventana top={} bottom={}\n", window.top, window.bottom);
            for i in (0..items.Length()?).rev().take(40) {
                let item = items.GetElement(i)?;
                if !string(&item.CachedAutomationId()?).starts_with("chat-messages-") {
                    continue;
                }
                let rect = item.CachedBoundingRectangle()?;
                let kids = item
                    .GetCachedChildren()
                    .and_then(|c| c.Length())
                    .unwrap_or(-1);
                let mut parts = Parts::default();
                walk(&item, &mut parts, Zone::Other);
                detail += &format!(
                    "  rect top={} bottom={} hijos_cache={} autor={:?} texto={} car.\n",
                    rect.top,
                    rect.bottom,
                    kids,
                    parts.author.as_ref().map(|a| a.chars().count()),
                    parts.text.chars().count()
                );
            }
            Ok(format!(
                "{} ListItem: {prefixes:?}\n{detail}",
                items.Length()?
            ))
        }
    }

    /// Mensajes visibles en la ventana `hwnd`, de arriba abajo.
    pub fn read(&self, hwnd: isize) -> Result<Vec<Message>> {
        // SAFETY: llamadas COM de solo lectura; `hwnd` puede haber dejado de
        // existir, en cuyo caso UI Automation devuelve un error, no UB.
        unsafe {
            let root = self.uia.ElementFromHandle(HWND(hwnd as *mut _))?;
            let window = root.CurrentBoundingRectangle()?;
            let items =
                root.FindAllBuildCache(TreeScope_Descendants, &self.list_items, &self.cache)?;

            let mut messages = Vec::new();
            // Los mensajes seguidos de una misma persona no repiten el nombre.
            let mut last_author = String::new();
            for i in 0..items.Length()? {
                let item = items.GetElement(i)?;
                let id = string(&item.CachedAutomationId()?);
                let Some(id) = id.strip_prefix("chat-messages-") else {
                    continue; // canales, miembros, etc.
                };
                let mut parts = Parts::default();
                walk(&item, &mut parts, Zone::Other);
                if let Some(author) = parts.author.take() {
                    last_author = author;
                }
                let rect = item.CachedBoundingRectangle()?;
                let visible =
                    rect.bottom > window.top && rect.top < window.bottom && rect.bottom > rect.top;
                let text = parts.text.trim();
                if visible && !text.is_empty() {
                    messages.push(Message {
                        id: id.rsplit('-').next().unwrap_or(id).to_owned(),
                        author: last_author.clone(),
                        text: text.to_owned(),
                    });
                }
            }
            Ok(messages)
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Zone {
    Other,
    Author,
    Content,
}

#[derive(Default)]
struct Parts {
    author: Option<String>,
    text: String,
    /// Borde inferior del último trozo de texto: si el siguiente empieza más
    /// abajo, es otra línea del mensaje.
    last_bottom: Option<i32>,
}

fn walk(element: &IUIAutomationElement, parts: &mut Parts, zone: Zone) {
    // SAFETY: solo se leen propiedades en caché del subárbol pedido.
    let Ok(children) = (unsafe { element.GetCachedChildren() }) else {
        return; // sin hijos
    };
    // SAFETY: lectura de la caché COM de un elemento vivo obtenido arriba.
    let len = unsafe { children.Length() }.unwrap_or(0);
    for i in 0..len {
        // SAFETY: lectura de la caché COM de un elemento vivo obtenido arriba.
        let Ok(child) = (unsafe { children.GetElement(i) }) else {
            continue;
        };
        // SAFETY: lectura de la caché COM de un elemento vivo obtenido arriba.
        let id = unsafe { child.CachedAutomationId() }
            .map(|s| string(&s))
            .unwrap_or_default();
        // SAFETY: lectura de la caché COM de un elemento vivo obtenido arriba.
        let class = unsafe { child.CachedClassName() }
            .map(|s| string(&s))
            .unwrap_or_default();
        // Tooltips y textos solo para lectores de pantalla ("Editado", fechas
        // completas...), y la cita del mensaje al que se responde.
        if class.contains("hiddenVisually") || id.starts_with("message-reply-context-") {
            continue;
        }
        if id.starts_with("message-content-") {
            walk(&child, parts, Zone::Content);
            continue;
        }
        if id.starts_with("message-username-") {
            walk(&child, parts, Zone::Author);
            continue;
        }

        // SAFETY: lectura de la caché COM de un elemento vivo obtenido arriba.
        let kind = unsafe { child.CachedControlType() }.unwrap_or_default();
        let is_textual = kind == UIA_TextControlTypeId
            || kind == UIA_ButtonControlTypeId
            || kind == UIA_HyperlinkControlTypeId;
        // SAFETY: lectura de la caché COM de un elemento vivo obtenido arriba.
        let name = unsafe { child.CachedName() }
            .map(|s| string(&s))
            .unwrap_or_default();

        match zone {
            Zone::Author
                if parts.author.is_none()
                    && kind == UIA_ButtonControlTypeId
                    && !name.is_empty() =>
            {
                parts.author = Some(name);
            }
            // Un trozo de texto, una mención o un enlace: se toma su nombre
            // completo y no se baja más (sus hijos repetirían el texto).
            Zone::Content if is_textual && !name.is_empty() => {
                // SAFETY: lectura de la caché COM de un elemento vivo obtenido arriba.
                let rect = unsafe { child.CachedBoundingRectangle() }.unwrap_or(RECT::default());
                if parts.last_bottom.is_some_and(|bottom| rect.top >= bottom) {
                    parts.text.push('\n');
                }
                parts.text.push_str(&name);
                parts.last_bottom = Some(rect.bottom);
            }
            _ => walk(&child, parts, zone),
        }
    }
}

/// BSTR de UI Automation a `String` (los BSTR son UTF-16).
fn string(bstr: &windows::core::BSTR) -> String {
    String::from_utf16_lossy(bstr)
}

fn int_variant(value: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { lVal: value },
            }),
        },
    }
}
