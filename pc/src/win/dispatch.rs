//! Chiamate COM per nome ("late binding"), indipendenti dalla versione del programma.

use windows::Win32::Foundation::DISP_E_EXCEPTION;
use windows::Win32::System::Com::{
    CLSIDFromProgID, DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO, IDispatch,
};
use windows::Win32::System::Ole::{DISPID_PROPERTYPUT, GetActiveObject};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Error, GUID, HRESULT, HSTRING, Interface, PCWSTR, Result};

const LOCALE: u32 = 0x0409;

#[derive(Clone)]
pub struct Object(IDispatch);

/// L'istanza già in esecuzione di un programma.
pub fn running(prog_id: &str) -> Result<Object> {
    unsafe {
        let clsid = CLSIDFromProgID(&HSTRING::from(prog_id))?;
        let mut unknown = None;
        GetActiveObject(&clsid, None, &mut unknown)?;
        Ok(Object(unknown.ok_or_else(Error::empty)?.cast()?))
    }
}

impl Object {
    fn invoke(&self, name: &str, flags: DISPATCH_FLAGS, mut args: Vec<VARIANT>) -> Result<VARIANT> {
        unsafe {
            let wide = HSTRING::from(name);
            let mut id = 0;
            self.0.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(wide.as_ptr()), 1, LOCALE, &mut id)?;
            args.reverse(); // COM vuole gli argomenti dall'ultimo al primo.
            let mut params =
                DISPPARAMS { rgvarg: args.as_mut_ptr(), cArgs: args.len() as u32, ..Default::default() };
            // Nelle assegnazioni il valore va indicato con questo nome convenzionale.
            let mut value_name = DISPID_PROPERTYPUT;
            if flags == DISPATCH_PROPERTYPUT {
                params.cNamedArgs = 1;
                params.rgdispidNamedArgs = &mut value_name;
            }
            let mut result = VARIANT::default();
            let mut exception = EXCEPINFO::default();
            let call = self.0.Invoke(
                id,
                &GUID::zeroed(),
                LOCALE,
                flags,
                &params,
                Some(&mut result),
                Some(&mut exception),
                None,
            );
            // Le stringhe dell'eccezione appartengono a chi chiama.
            let description = std::mem::ManuallyDrop::take(&mut exception.bstrDescription);
            drop(std::mem::ManuallyDrop::take(&mut exception.bstrSource));
            drop(std::mem::ManuallyDrop::take(&mut exception.bstrHelpFile));
            match call {
                Err(e) if e.code() == DISP_E_EXCEPTION => {
                    Err(Error::new(HRESULT(exception.scode), description.to_string()))
                }
                other => other.map(|()| result),
            }
        }
    }

    pub fn get(&self, name: &str) -> Result<VARIANT> {
        self.invoke(name, DISPATCH_PROPERTYGET, Vec::new())
    }

    pub fn text(&self, name: &str) -> Result<String> {
        Ok(BSTR::try_from(&self.get(name)?)?.to_string())
    }

    pub fn number(&self, name: &str) -> Result<i32> {
        i32::try_from(&self.get(name)?)
    }

    pub fn flag(&self, name: &str) -> Result<bool> {
        bool::try_from(&self.get(name)?)
    }

    pub fn object(&self, name: &str) -> Result<Object> {
        Ok(Object(IDispatch::try_from(&self.get(name)?)?))
    }

    pub fn item(&self, key: impl Into<VARIANT>) -> Result<Object> {
        let item = self.invoke("Item", DISPATCH_PROPERTYGET | DISPATCH_METHOD, vec![key.into()])?;
        Ok(Object(IDispatch::try_from(&item)?))
    }

    pub fn set(&self, name: &str, value: impl Into<VARIANT>) -> Result<()> {
        self.invoke(name, DISPATCH_PROPERTYPUT, vec![value.into()]).map(drop)
    }

    pub fn call(&self, name: &str, args: Vec<VARIANT>) -> Result<()> {
        self.invoke(name, DISPATCH_METHOD, args).map(drop)
    }

    /// Il nome dell'interfaccia, per esempio "PlanarSketch".
    pub fn type_name(&self) -> Result<String> {
        unsafe {
            let info = self.0.GetTypeInfo(0, LOCALE)?;
            let mut name = BSTR::default();
            info.GetDocumentation(-1, Some(&mut name), None, std::ptr::null_mut(), None)?;
            Ok(name.to_string())
        }
    }
}
