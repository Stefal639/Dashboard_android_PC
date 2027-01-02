//! Legge e cambia le schede dei browser come fanno gli strumenti di accessibilità:
//! non servono estensioni e si vedono solo i titoli, non il contenuto delle pagine.

use crate::protocol::BrowserTab;
use crate::tabs::clean_title;
use std::collections::VecDeque;
use std::sync::mpsc;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, SAFEARRAY};
use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationLegacyIAccessiblePattern,
    IUIAutomationSelectionItemPattern, TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId,
    UIA_LegacyIAccessiblePatternId, UIA_SelectionItemPatternId, UIA_TabControlTypeId, UIA_TabItemControlTypeId,
};
use windows::core::{Interface, Result};

const ANSWER_LIMIT: Duration = Duration::from_secs(4);
/// La striscia delle schede è vicina alla radice: oltre si sta guardando altro.
const MAX_ELEMENTS: usize = 400;

/// Le schede di una finestra, da sinistra a destra.
pub fn list(window: i64) -> std::result::Result<Vec<BrowserTab>, String> {
    automation(move |automation| {
        let mut tabs = Vec::new();
        for element in elements(automation, window)? {
            let name = unsafe { element.CurrentName()? }.to_string();
            let active = selection(&element).and_then(|s| unsafe { s.CurrentIsSelected() }).is_ok_and(|s| s.as_bool());
            tabs.push(BrowserTab { id: id(window, &element)?, title: clean_title(&name).to_owned(), active });
        }
        Ok(tabs)
    })
}

/// La finestra a cui appartiene una scheda.
pub fn window_of(tab: &str) -> Option<i64> {
    tab.split_once('/')?.0.parse().ok()
}

/// `false` se la scheda non c'è più.
pub fn select(tab: &str) -> std::result::Result<bool, String> {
    let (tab, window) = (tab.to_owned(), window_of(tab).ok_or("Scheda sconosciuta")?);
    automation(move |automation| {
        for element in elements(automation, window)? {
            if id(window, &element)? == tab {
                let selected = selection(&element).and_then(|s| unsafe { s.Select() });
                return selected.or_else(|_| legacy(&element).and_then(|l| unsafe { l.DoDefaultAction() })).map(|()| true);
            }
        }
        Ok(false)
    })
}

fn selection(element: &IUIAutomationElement) -> Result<IUIAutomationSelectionItemPattern> {
    unsafe { element.GetCurrentPattern(UIA_SelectionItemPatternId)?.cast() }
}

fn legacy(element: &IUIAutomationElement) -> Result<IUIAutomationLegacyIAccessiblePattern> {
    unsafe { element.GetCurrentPattern(UIA_LegacyIAccessiblePatternId)?.cast() }
}

/// Un browser bloccato non deve fermare anche la dashboard: oltre il limite si rinuncia.
fn automation<T: Send + 'static>(
    work: impl FnOnce(&IUIAutomation2) -> Result<T> + Send + 'static,
) -> std::result::Result<T, String> {
    let (sender, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let result = (|| unsafe {
            let automation: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_ALL)?;
            automation.SetConnectionTimeout(1500)?;
            automation.SetTransactionTimeout(1500)?;
            work(&automation)
        })();
        let _ = sender.send(result);
        if initialized {
            unsafe { CoUninitialize() };
        }
    });
    let result = answer.recv_timeout(ANSWER_LIMIT).map_err(|_| "Il browser non risponde")?;
    result.map_err(|e| format!("Schede non disponibili: {}", e.message()))
}

/// Cerca la striscia senza entrare nelle pagine, che possono contenere altre "schede".
fn elements(automation: &IUIAutomation2, window: i64) -> Result<Vec<IUIAutomationElement>> {
    unsafe {
        let walker = automation.ControlViewWalker()?;
        let is_tab = automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TabItemControlTypeId.0))?;
        let mut queue = VecDeque::from([automation.ElementFromHandle(HWND(window as isize as *mut _))?]);
        let mut seen = 0;
        while let Some(element) = queue.pop_front() {
            seen += 1;
            if seen > MAX_ELEMENTS {
                break;
            }
            let kind = element.CurrentControlType()?;
            if kind == UIA_DocumentControlTypeId {
                continue;
            }
            if kind == UIA_TabControlTypeId {
                let found = element.FindAll(TreeScope_Descendants, &is_tab)?;
                let count = found.Length()?;
                if count > 0 {
                    return (0..count).map(|i| found.GetElement(i)).collect();
                }
            }
            // Alla fine dell'elenco la chiamata restituisce un errore "vuoto".
            let mut child = walker.GetFirstChildElement(&element).ok();
            while let Some(current) = child {
                child = walker.GetNextSiblingElement(&current).ok();
                queue.push_back(current);
            }
        }
        Ok(Vec::new())
    }
}

/// Resta uguale finché la scheda è aperta, anche se viene spostata.
fn id(window: i64, element: &IUIAutomationElement) -> Result<String> {
    unsafe {
        let array: *mut SAFEARRAY = element.GetRuntimeId()?;
        let read = || -> Result<String> {
            let mut parts = Vec::new();
            for i in SafeArrayGetLBound(array, 1)?..=SafeArrayGetUBound(array, 1)? {
                let mut part = 0i32;
                SafeArrayGetElement(array, &i, (&raw mut part).cast())?;
                parts.push(part.to_string());
            }
            Ok(format!("{window}/{}", parts.join(".")))
        };
        let result = read();
        let _ = SafeArrayDestroy(array);
        result
    }
}
