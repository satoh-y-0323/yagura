//! Windows side of [`crate::desktop_notice`]: the toast, the facts its route
//! is decided from, and the COM activator.
//!
//! COM, WinRT and the shell are reached through `windows` 0.62 (the alias
//! `windows_062`); the token and registry reads share the 0.52 helpers of the
//! parent module.

use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{CloseHandle, HANDLE, PSID};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    TokenIntegrityLevel, TokenIsAppContainer, TokenUser,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
};
use windows_062::Data::Xml::Dom::XmlDocument;
use windows_062::Foundation::TypedEventHandler;
use windows_062::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows_062::Win32::Foundation::{
    CLASS_E_NOAGGREGATION, E_ACCESSDENIED, E_INVALIDARG, E_POINTER, E_UNEXPECTED, PROPERTYKEY,
};
use windows_062::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_ToastActivatorCLSID,
};
use windows_062::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PropVariantClear, PropVariantToGUID, PropVariantToStringAlloc,
};
use windows_062::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoAddRefServerProcess,
    CoCreateInstance, CoImpersonateClient, CoInitializeEx, CoRegisterClassObject,
    CoReleaseServerProcess, CoRevertToSelf, CoRevokeClassObject, CoTaskMemFree, CoUninitialize,
    IClassFactory, IClassFactory_Impl, IPersistFile, REGCLS_MULTIPLEUSE, STGM_READ,
};
use windows_062::Win32::UI::Notifications::{
    INotificationActivationCallback, INotificationActivationCallback_Impl,
    NOTIFICATION_USER_INPUT_DATA,
};
use windows_062::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows_062::Win32::UI::Shell::{
    FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows_core::{BOOL, GUID, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, Ref, implement};

use crate::OsError;
use crate::desktop_notice::{
    CallerFacts, DesktopNoticeAvailability, MAX_NOTICE_LAUNCH_BYTES, NOTICE_ACTIVATOR_CLSID,
    NoticeRoute, NoticeRouteFacts, NoticeShortcut, availability_from_setting, caller_allowed,
    may_register,
};

/// What the activator does with a click: it gets the toast's `invokedArgs`
/// (its `launch`), and the click's `Activate` returns once it has returned.
/// Clicks may arrive on several threads at once.
pub type NoticeHandler = Arc<dyn Fn(&str) + Send + Sync>;

fn com_failure(call: &'static str, error: &windows_core::Error) -> OsError {
    OsError::Io(std::io::Error::other(format!("{call} failed: {error}")))
}

// ---------------------------------------------------------------------
// The toast
// ---------------------------------------------------------------------

/// The toast as an XML document. User text only ever becomes text and
/// attribute values: nothing is spliced into markup.
fn toast_document(
    route: NoticeRoute,
    title: &str,
    body: Option<&str>,
    launch: &str,
) -> windows_core::Result<XmlDocument> {
    let document = XmlDocument::new()?;
    let toast = document.CreateElement(&HSTRING::from("toast"))?;
    // A launch on an in-process toast would turn a click on its body into an
    // action, so only the COM route carries one.
    if route == NoticeRoute::Com {
        toast.SetAttribute(&HSTRING::from("launch"), &HSTRING::from(launch))?;
    }
    document.AppendChild(&toast)?;
    let visual = document.CreateElement(&HSTRING::from("visual"))?;
    toast.AppendChild(&visual)?;
    let binding = document.CreateElement(&HSTRING::from("binding"))?;
    binding.SetAttribute(&HSTRING::from("template"), &HSTRING::from("ToastGeneric"))?;
    visual.AppendChild(&binding)?;
    for line in std::iter::once(title).chain(body) {
        let text = document.CreateElement(&HSTRING::from("text"))?;
        text.SetInnerText(&HSTRING::from(xml_text(line)))?;
        binding.AppendChild(&text)?;
    }
    Ok(document)
}

/// `text` with every character outside XML 1.0's `Char` written out as the
/// WebView writes a hidden character (`\u{FFFF}`).
// `SetInnerText` fails on such a character, which would drop the whole notice.
fn xml_text(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for ch in text.chars() {
        if is_xml_char(ch) {
            written.push(ch);
        } else {
            written.push_str(&format!("\\u{{{:04X}}}", u32::from(ch)));
        }
    }
    written
}

fn is_xml_char(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\r' | '\u{20}'..='\u{FFFD}' | '\u{10000}'..)
}

/// The XML of the toast [`show`] would show with this title and body.
///
/// # Errors
///
/// Returns [`OsError::Io`] when the system's XML document fails.
pub fn notice_xml(
    route: NoticeRoute,
    title: &str,
    body: &str,
    launch: &str,
) -> Result<String, OsError> {
    toast_document(route, title, Some(body), launch)
        .and_then(|document| document.GetXml())
        .map(|xml| xml.to_string())
        .map_err(|error| com_failure("building the toast XML", &error))
}

/// Shows a toast under the route's AUMID.
///
/// On [`NoticeRoute::Com`] the toast carries `launch` and its click comes to
/// the registered [`NoticeActivator`]; `on_click_in_process` is not used. On
/// the other routes the toast carries no launch and `on_click_in_process` runs
/// when the toast is clicked while on screen. No thread waits for the toast.
///
/// # Errors
///
/// Returns [`OsError::Io`] when the toast cannot be built or the system
/// refuses to show it.
pub fn show(
    route: NoticeRoute,
    title: &str,
    body: Option<&str>,
    launch: &str,
    on_click_in_process: impl Fn() + Send + 'static,
) -> Result<(), OsError> {
    let shown = || -> windows_core::Result<()> {
        let toast = ToastNotification::CreateToastNotification(&toast_document(
            route, title, body, launch,
        )?)?;
        if route != NoticeRoute::Com {
            toast.Activated(&TypedEventHandler::new(move |_, _| {
                // The event comes through a COM call: a panic must not cross it.
                let _ = catch_unwind(AssertUnwindSafe(&on_click_in_process));
                Ok(())
            }))?;
        }
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(
            route.app_user_model_id(),
        ))?
        .Show(&toast)
    };
    shown().map_err(|error| com_failure("showing the toast", &error))
}

/// Whether the system shows notices of the route's AUMID, read from its
/// notifier's `Setting`, as [`availability_from_setting`] maps it. A notifier
/// or setting that cannot be read is [`DesktopNoticeAvailability::Unknown`].
#[must_use]
pub fn availability(route: NoticeRoute) -> DesktopNoticeAvailability {
    let setting = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(
        route.app_user_model_id(),
    ))
    .and_then(|notifier| notifier.Setting());
    if let Err(error) = &setting {
        tracing::debug!(%error, "failed to read whether the system shows desktop notices");
    }
    availability_from_setting(route, setting.ok())
}

// ---------------------------------------------------------------------
// The route's facts
// ---------------------------------------------------------------------

impl NoticeRouteFacts {
    /// Reads the two facts for this exe: `LocalServer32` of
    /// [`NOTICE_ACTIVATOR_CLSID`] under `HKCU\Software\Classes\CLSID`, and the
    /// Start menu shortcut `<product_name>.lnk` in the user's Programs folder.
    /// A fact that cannot be read is `None`, which keeps the click in process.
    ///
    /// # Errors
    ///
    /// Returns [`OsError::Io`] when the path of this exe cannot be read.
    pub fn read(product_name: &str) -> Result<Self, OsError> {
        Ok(Self {
            current_exe: std::env::current_exe()?,
            local_server: local_server_value(),
            shortcut: start_menu_shortcut(product_name),
        })
    }
}

fn wide_nul(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

fn until_nul(wide: &[u16]) -> &[u16] {
    let end = wide
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(wide.len());
    &wide[..end]
}

fn local_server_value() -> Option<String> {
    let subkey = format!(r"Software\Classes\CLSID\{{{NOTICE_ACTIVATOR_CLSID:?}}}\LocalServer32");
    let subkey = wide_nul(OsStr::new(&subkey));
    let read = |data: Option<*mut c_void>, size: &mut u32| {
        // SAFETY: `subkey` is NUL-terminated and outlives the call; `data`,
        // when given, points at `size` writable bytes.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                windows::core::PCWSTR(subkey.as_ptr()),
                windows::core::PCWSTR::null(),
                RRF_RT_REG_SZ,
                None,
                data,
                Some(size),
            )
        }
    };
    let mut size = 0u32;
    read(None, &mut size).ok()?;
    let mut value = vec![0u16; (size as usize).div_ceil(2)];
    read(Some(value.as_mut_ptr().cast()), &mut size).ok()?;
    String::from_utf16(until_nul(&value)).ok()
}

fn start_menu_shortcut(product_name: &str) -> Option<NoticeShortcut> {
    // The name comes from the app's configuration; it must stay one file name.
    if Path::new(product_name).file_name() != Some(OsStr::new(product_name)) {
        return None;
    }
    // On a thread of its own so the caller's COM apartment, whatever it is,
    // is left alone.
    std::thread::scope(|scope| {
        scope
            .spawn(|| read_shortcut(product_name))
            .join()
            .ok()
            .flatten()
    })
}

fn read_shortcut(product_name: &str) -> Option<NoticeShortcut> {
    let _apartment = Apartment::enter().ok()?;
    let path = programs_folder()?.join(format!("{product_name}.lnk"));
    if !path.is_file() {
        return None;
    }
    // SAFETY: plain in-process COM activation on this thread's apartment.
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = link.cast().ok()?;
    // SAFETY: the HSTRING is NUL-terminated and outlives the call.
    unsafe { file.Load(&HSTRING::from(path.as_os_str()), STGM_READ) }.ok()?;
    let mut target = vec![0u16; 32_768];
    // SAFETY: the buffer is writable for its whole length, and no find data
    // is asked for.
    unsafe { link.GetPath(&mut target, std::ptr::null_mut(), 0) }.ok()?;
    let store: IPropertyStore = link.cast().ok()?;
    Some(NoticeShortcut {
        target: PathBuf::from(OsString::from_wide(until_nul(&target))),
        app_user_model_id: property(&store, &PKEY_AppUserModel_ID, |value| {
            // SAFETY: `value` is a live PROPVARIANT; the string it returns is
            // copied and then freed with CoTaskMemFree once.
            unsafe {
                let text = PropVariantToStringAlloc(value).ok()?;
                let owned = text.to_string().ok();
                CoTaskMemFree(Some(text.0.cast_const().cast()));
                owned.filter(|owned| !owned.is_empty())
            }
        }),
        toast_activator_clsid: property(&store, &PKEY_AppUserModel_ToastActivatorCLSID, |value| {
            // SAFETY: `value` is a live PROPVARIANT.
            unsafe { PropVariantToGUID(value) }.ok()
        }),
    })
}

fn programs_folder() -> Option<PathBuf> {
    // SAFETY: the returned string is copied and then freed with CoTaskMemFree once.
    unsafe {
        let folder: PWSTR = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None).ok()?;
        let path = PathBuf::from(OsString::from_wide(folder.as_wide()));
        CoTaskMemFree(Some(folder.0.cast_const().cast()));
        Some(path)
    }
}

/// Reads one property of `store` through `convert`, clearing the value after.
fn property<T>(
    store: &IPropertyStore,
    key: &PROPERTYKEY,
    convert: impl FnOnce(&PROPVARIANT) -> Option<T>,
) -> Option<T> {
    // SAFETY: `key` outlives the call.
    let mut value = unsafe { store.GetValue(key) }.ok()?;
    let converted = convert(&value);
    // SAFETY: `value` came from GetValue and is cleared exactly once.
    let _ = unsafe { PropVariantClear(&mut value) };
    converted
}

/// This thread inside the process's multithreaded apartment until dropped.
struct Apartment;

impl Apartment {
    fn enter() -> Result<Self, OsError> {
        // SAFETY: balanced by CoUninitialize in `drop` on the same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map(|()| Self)
            .map_err(|error| com_failure("CoInitializeEx", &error))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: this thread entered the apartment in `enter`.
        unsafe { CoUninitialize() };
    }
}

// ---------------------------------------------------------------------
// Tokens
// ---------------------------------------------------------------------

fn token_facts(token: HANDLE) -> Option<CallerFacts> {
    let user = super::token_information(token, TokenUser).ok()?;
    let user_sid = super::sid_to_string(super::token_user_sid(&user)).ok()?;
    let label = super::token_information(token, TokenIntegrityLevel).ok()?;
    // SAFETY: the buffer was filled by GetTokenInformation(TokenIntegrityLevel),
    // so it starts with a TOKEN_MANDATORY_LABEL whose SID points inside it.
    let label_sid = unsafe { (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid };
    let integrity_rid = last_sub_authority(label_sid)?;
    // TokenIsAppContainer is one DWORD at the start of the buffer.
    let container = super::token_information(token, TokenIsAppContainer).ok()?;
    let app_container = container
        .first()
        .is_some_and(|word| word & 0xFFFF_FFFF != 0);
    Some(CallerFacts {
        user_sid,
        integrity_rid,
        app_container,
    })
}

fn last_sub_authority(sid: PSID) -> Option<u32> {
    if sid.is_invalid() {
        return None;
    }
    // SAFETY: `sid` points at a valid SID inside a token buffer the caller
    // keeps alive; the index read is below its sub-authority count.
    unsafe {
        let last = u32::from(*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, last))
    }
}

fn own_facts() -> Result<CallerFacts, OsError> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle of this process needs no closing; the token
    // opened here is closed below.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|_| OsError::Security("failed to open this process's token".to_owned()))?;
    let facts = token_facts(token);
    // SAFETY: `token` was opened above and is closed once.
    let _ = unsafe { CloseHandle(token) };
    facts.ok_or_else(|| OsError::Security("failed to read this process's token".to_owned()))
}

/// Reverts the thread to its own token when dropped, on every path.
struct Impersonation;

impl Drop for Impersonation {
    fn drop(&mut self) {
        // SAFETY: called on the thread that tried to impersonate; reverting a
        // thread that is not impersonating changes nothing.
        let _ = unsafe { CoRevertToSelf() };
    }
}

/// The facts of the client of the COM call this thread is serving, or `None`
/// when it cannot be impersonated (a call from this process itself) or its
/// token cannot be read.
fn caller_facts() -> Option<CallerFacts> {
    let _revert = Impersonation;
    // SAFETY: called on the thread COM dispatched the call to.
    unsafe { CoImpersonateClient() }.ok()?;
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle of this thread needs no closing; the token
    // opened here is closed below. The access check uses this process's own
    // token (OpenAsSelf), not the client's.
    unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut token) }.ok()?;
    let facts = token_facts(token);
    // SAFETY: `token` was opened above and is closed once.
    let _ = unsafe { CloseHandle(token) };
    facts
}

// ---------------------------------------------------------------------
// The activator
// ---------------------------------------------------------------------

/// The COM server count of a process COM started for the activator: each
/// object it made, and each `LockServer`, holds the process.
struct ServerCount {
    released: Mutex<Option<Sender<()>>>,
}

impl ServerCount {
    fn add_ref(&self) {
        // SAFETY: plain call; balanced by `release`.
        unsafe { CoAddRefServerProcess() };
    }

    fn release(&self) {
        // SAFETY: plain call balancing an earlier `add_ref`.
        if unsafe { CoReleaseServerProcess() } == 0 {
            // At zero COM has suspended the class objects: tell the waiting
            // server that it may revoke and end.
            let released = self
                .released
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(released) = released {
                let _ = released.send(());
            }
        }
    }
}

/// What every object of the activator shares.
#[derive(Clone)]
struct Served {
    handler: NoticeHandler,
    own_sid: Arc<str>,
    count: Option<Arc<ServerCount>>,
}

#[implement(INotificationActivationCallback)]
struct Callback {
    served: Served,
}

impl Drop for Callback {
    fn drop(&mut self) {
        if let Some(count) = &self.served.count {
            count.release();
        }
    }
}

impl Callback {
    fn activate(&self, invoked_args: &PCWSTR) -> windows_core::Result<()> {
        if !caller_allowed(caller_facts().as_ref(), &self.served.own_sid) {
            tracing::warn!("refused a desktop notice activation from a caller it does not serve");
            return Err(E_ACCESSDENIED.into());
        }
        let args = if invoked_args.is_null() {
            String::new()
        } else {
            // SAFETY: COM hands a NUL-terminated string valid for the call.
            unsafe { invoked_args.to_string() }
                .map_err(|_| windows_core::Error::from(E_INVALIDARG))?
        };
        if args.len() > MAX_NOTICE_LAUNCH_BYTES {
            tracing::warn!(
                bytes = args.len(),
                "refused a desktop notice activation over the launch limit"
            );
            return Err(E_INVALIDARG.into());
        }
        (self.served.handler)(&args);
        Ok(())
    }
}

impl INotificationActivationCallback_Impl for Callback_Impl {
    fn Activate(
        &self,
        _app_user_model_id: &PCWSTR,
        invoked_args: &PCWSTR,
        _data: *const NOTIFICATION_USER_INPUT_DATA,
        _count: u32,
    ) -> windows_core::Result<()> {
        // The AUMID is the caller's to write and says nothing; the caller
        // check and the launch decide.
        catch_unwind(AssertUnwindSafe(|| self.activate(invoked_args)))
            .unwrap_or_else(|_| Err(E_UNEXPECTED.into()))
    }
}

#[implement(IClassFactory)]
struct Factory {
    served: Served,
}

impl Factory {
    fn create(
        &self,
        aggregated: bool,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> windows_core::Result<()> {
        if object.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: `object` is a non-null out pointer from COM.
        unsafe { object.write(std::ptr::null_mut()) };
        if aggregated {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        // Counted before the object exists: its drop releases the count,
        // even when the interface asked for is refused below.
        if let Some(count) = &self.served.count {
            count.add_ref();
        }
        let callback: IUnknown = Callback {
            served: self.served.clone(),
        }
        .into();
        // SAFETY: `iid` and `object` are non-null pointers from COM.
        unsafe { callback.query(iid, object) }.ok()
    }
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<'_, IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> windows_core::Result<()> {
        let aggregated = outer.is_some();
        catch_unwind(AssertUnwindSafe(|| self.create(aggregated, iid, object)))
            .unwrap_or_else(|_| Err(E_UNEXPECTED.into()))
    }

    fn LockServer(&self, lock: BOOL) -> windows_core::Result<()> {
        if let Some(count) = &self.served.count {
            if lock.as_bool() {
                count.add_ref();
            } else {
                count.release();
            }
        }
        Ok(())
    }
}

/// The activator's class object registered from this thread's
/// multithreaded apartment; revoked, and the apartment left, when dropped.
struct Registration {
    cookie: u32,
    _apartment: Apartment,
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: `cookie` came from CoRegisterClassObject and is revoked once.
        if let Err(error) = unsafe { CoRevokeClassObject(self.cookie) } {
            tracing::debug!(%error, "revoking the desktop notice activator failed");
        }
    }
}

fn register_here(
    clsid: &GUID,
    handler: NoticeHandler,
    count: Option<Arc<ServerCount>>,
) -> Result<Registration, OsError> {
    let apartment = Apartment::enter()?;
    let own = own_facts()?;
    if !may_register(own.integrity_rid) {
        return Err(OsError::Security(format!(
            "the desktop notice activator is not registered below medium integrity \
             (integrity {:#x})",
            own.integrity_rid
        )));
    }
    let factory: IClassFactory = Factory {
        served: Served {
            handler,
            own_sid: own.user_sid.into(),
            count,
        },
    }
    .into();
    // SAFETY: `clsid` and `factory` outlive the call; COM keeps its own
    // reference to the factory until the class is revoked.
    let cookie =
        unsafe { CoRegisterClassObject(clsid, &factory, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) }
            .map_err(|error| com_failure("CoRegisterClassObject", &error))?;
    Ok(Registration {
        cookie,
        _apartment: apartment,
    })
}

/// The notice activator registered by the GUI that holds an instance.
///
/// Dropping it ends it as [`NoticeActivator::end`] does.
pub struct NoticeActivator {
    end: Sender<()>,
}

impl NoticeActivator {
    /// Registers the activator for `clsid` ([`NOTICE_ACTIVATOR_CLSID`] in the
    /// product) from a thread of its own, and returns once other processes can
    /// create it. Each `Activate` from a caller [`caller_allowed`] lets
    /// through runs `handler` and returns after it.
    ///
    /// # Errors
    ///
    /// Returns [`OsError::Security`] without registering when this process's
    /// token cannot be read or it runs below medium integrity
    /// ([`may_register`]), and [`OsError::Io`] when the thread cannot start or
    /// COM refuses the registration.
    pub fn register(clsid: &GUID, handler: NoticeHandler) -> Result<NoticeActivator, OsError> {
        let clsid = *clsid;
        let (answer, registered) = channel();
        let (end, ended) = channel::<()>();
        std::thread::Builder::new()
            .name("notice-activator".to_owned())
            .spawn(move || match register_here(&clsid, handler, None) {
                Ok(registration) => {
                    let _ = answer.send(Ok(()));
                    // `end` and dropping the activator both end the wait.
                    let _ = ended.recv();
                    drop(registration);
                }
                Err(error) => {
                    let _ = answer.send(Err(error));
                }
            })?;
        registered.recv().map_err(|_| {
            OsError::Security("the desktop notice activator thread ended".to_owned())
        })??;
        Ok(NoticeActivator { end })
    }

    /// Serves `clsid` from the calling thread in a process COM started for
    /// it, until every object made and every server lock taken is released;
    /// then revokes the class and returns. `on_registered` runs once the class
    /// is registered, before the wait.
    ///
    /// The end is decided by the COM server count alone. If no object is ever
    /// created, this does not return.
    ///
    /// # Errors
    ///
    /// As [`NoticeActivator::register`], without registering; COM also
    /// refuses when the calling thread is in a single-threaded apartment.
    pub fn serve_until_released(
        clsid: &GUID,
        handler: NoticeHandler,
        on_registered: impl FnOnce(),
    ) -> Result<(), OsError> {
        let (released, all_released) = channel();
        let count = Arc::new(ServerCount {
            released: Mutex::new(Some(released)),
        });
        let registration = register_here(clsid, handler, Some(count))?;
        on_registered();
        let _ = all_released.recv();
        drop(registration);
        Ok(())
    }

    /// Asks the activator's thread to revoke the class and returns without
    /// waiting for it, or for an `Activate` still running.
    pub fn end(self) {
        let _ = self.end.send(());
    }
}
