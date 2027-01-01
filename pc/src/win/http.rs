//! Scaricamento di un file con il client di Windows, che usa già il proxy e i
//! certificati configurati nel sistema.

use super::media::wait;
use crate::calendar::FetchError;
use std::time::Duration;
use windows::Foundation::Uri;
use windows::Storage::Streams::DataReader;
use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior, HttpCacheWriteBehavior};
use windows::Web::Http::HttpClient;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{HSTRING, Result};

const LIMIT: Duration = Duration::from_secs(40);

pub fn get(url: &str) -> std::result::Result<Vec<u8>, FetchError> {
    let url = url.to_owned();
    // Un thread a parte, per non dipendere da come il chiamante usa COM.
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        download(&url)
    })
    .join()
    .map_err(|_| FetchError::Network("errore interno".into()))?
    .map_err(|e| FetchError::Network(e.message()))?
    .map_err(FetchError::Status)
}

fn download(url: &str) -> Result<std::result::Result<Vec<u8>, u16>> {
    let filter = HttpBaseProtocolFilter::new()?;
    filter.SetAllowUI(false)?;
    filter.CacheControl()?.SetReadBehavior(HttpCacheReadBehavior::MostRecent)?;
    // Il contenuto è privato: non deve restare su disco.
    filter.CacheControl()?.SetWriteBehavior(HttpCacheWriteBehavior::NoCache)?;
    let client = HttpClient::Create(&filter)?;
    let request = client.GetAsync(&Uri::CreateUri(&HSTRING::from(url))?)?;
    wait(&request, LIMIT)?;
    let response = request.GetResults()?;
    if !response.IsSuccessStatusCode()? {
        return Ok(Err(response.StatusCode()?.0 as u16));
    }
    let request = response.Content()?.ReadAsBufferAsync()?;
    wait(&request, LIMIT)?;
    let buffer = request.GetResults()?;
    let mut bytes = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
    Ok(Ok(bytes))
}
