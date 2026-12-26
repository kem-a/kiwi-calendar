// Hand-written wrappers for functions the generator cannot handle
// (async calls, out-parameters, lists, callbacks).

use crate::auto::*;
use crate::ffi;
use glib::prelude::*;
use glib::thread_guard::ThreadGuard;
use glib::translate::*;
use std::future::Future;
use std::os::raw::{c_char, c_int, c_uint};
use std::pin::Pin;
use std::ptr;

pub type AsyncResult<T> = Result<T, glib::Error>;
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = AsyncResult<T>> + 'static>>;

type FinishFn<R> = unsafe fn(*mut glib::gobject_ffi::GObject, *mut gio::ffi::GAsyncResult) -> AsyncResult<R>;

struct AsyncData<R, F> {
    callback: ThreadGuard<F>,
    finish: FinishFn<R>,
}

unsafe extern "C" fn async_trampoline<R, F: FnOnce(AsyncResult<R>) + 'static>(
    source: *mut glib::gobject_ffi::GObject,
    res: *mut gio::ffi::GAsyncResult,
    data: glib::ffi::gpointer,
) {
    unsafe {
        let data = Box::from_raw(data as *mut AsyncData<R, F>);
        let result = (data.finish)(source, res);
        (data.callback.into_inner())(result);
    }
}

/// Starts a GIO-style async call. `start` receives the C callback and user data.
fn run_async<R: 'static, F: FnOnce(AsyncResult<R>) + 'static>(
    callback: F,
    finish: FinishFn<R>,
    start: impl FnOnce(gio::ffi::GAsyncReadyCallback, glib::ffi::gpointer),
) {
    let data = Box::new(AsyncData { callback: ThreadGuard::new(callback), finish });
    start(Some(async_trampoline::<R, F>), Box::into_raw(data) as glib::ffi::gpointer);
}

fn error_or<T>(error: *mut glib::ffi::GError, value: impl FnOnce() -> T) -> AsyncResult<T> {
    if error.is_null() { Ok(value()) } else { Err(unsafe { from_glib_full(error) }) }
}

/// Builds a GSList of borrowed pointers; the items must outlive the list, free it with g_slist_free.
fn slist_of<'a, T: ToGlibPtr<'a, *const P> + 'a, P>(items: &'a [T]) -> *mut glib::ffi::GSList {
    let mut list: *mut glib::ffi::GSList = ptr::null_mut();
    for item in items.iter().rev() {
        let p: *const P = item.to_glib_none().0;
        list = unsafe { glib::ffi::g_slist_prepend(list, p as glib::ffi::gpointer) };
    }
    list
}

fn cancellable_ptr(c: Option<&gio::Cancellable>) -> *mut gio::ffi::GCancellable {
    ToGlibPtr::<*const gio::ffi::GCancellable>::to_glib_none(&c).0 as *mut _
}

/// Wraps a callback-style method into a future that is cancelled when dropped.
macro_rules! future_of {
    ($obj:expr, $ret:ty, |$o:ident, $c:ident, $cb:ident| $call:expr) => {{
        Box::pin(gio::GioFuture::new($obj, move |$o, $c, send| {
            let $cb = move |res: AsyncResult<$ret>| send.resolve(res);
            $call
        }))
    }};
}

// ------------------------------------------------------------------ EClient

pub trait EClientExtManual: IsA<EClient> + 'static {
    fn refresh<F: FnOnce(AsyncResult<()>) + 'static>(&self, cancellable: Option<&gio::Cancellable>, callback: F) {
        unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<()> {
            let mut e = ptr::null_mut();
            unsafe { ffi::e_client_refresh_finish(s as *mut _, r, &mut e) };
            error_or(e, || ())
        }
        let obj = self.as_ref().to_glib_none().0;
        run_async(callback, finish, |cb, data| unsafe {
            ffi::e_client_refresh(obj, cancellable_ptr(cancellable), cb, data)
        });
    }

    fn refresh_future(&self) -> BoxFuture<()> {
        future_of!(self.as_ref(), (), |o, c, cb| o.refresh(Some(c), cb))
    }
}
impl<O: IsA<EClient>> EClientExtManual for O {}

// ------------------------------------------------------------------ ECalClient

pub trait ECalClientExtManual: IsA<ECalClient> + 'static {
    fn create_object<F: FnOnce(AsyncResult<Option<glib::GString>>) + 'static>(
        &self,
        icalcomp: &ICalComponent,
        opflags: ffi::ECalOperationFlags,
        cancellable: Option<&gio::Cancellable>,
        callback: F,
    ) {
        unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<Option<glib::GString>> {
            let mut e = ptr::null_mut();
            let mut uid: *mut c_char = ptr::null_mut();
            unsafe { ffi::e_cal_client_create_object_finish(s as *mut _, r, &mut uid, &mut e) };
            error_or(e, || unsafe { from_glib_full(uid) })
        }
        let obj = self.as_ref().to_glib_none().0;
        let comp: *const ffi::ICalComponent = icalcomp.to_glib_none().0;
        run_async(callback, finish, |cb, data| unsafe {
            ffi::e_cal_client_create_object(obj, comp as *mut _, opflags, cancellable_ptr(cancellable), cb, data)
        });
    }

    fn create_object_future(&self, icalcomp: &ICalComponent, opflags: ffi::ECalOperationFlags) -> BoxFuture<Option<glib::GString>> {
        let icalcomp = icalcomp.clone();
        future_of!(self.as_ref(), Option<glib::GString>, |o, c, cb| o.create_object(&icalcomp, opflags, Some(c), cb))
    }

    fn modify_object<F: FnOnce(AsyncResult<()>) + 'static>(
        &self,
        icalcomp: &ICalComponent,
        mod_: ffi::ECalObjModType,
        opflags: ffi::ECalOperationFlags,
        cancellable: Option<&gio::Cancellable>,
        callback: F,
    ) {
        unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<()> {
            let mut e = ptr::null_mut();
            unsafe { ffi::e_cal_client_modify_object_finish(s as *mut _, r, &mut e) };
            error_or(e, || ())
        }
        let obj = self.as_ref().to_glib_none().0;
        let comp: *const ffi::ICalComponent = icalcomp.to_glib_none().0;
        run_async(callback, finish, |cb, data| unsafe {
            ffi::e_cal_client_modify_object(obj, comp as *mut _, mod_, opflags, cancellable_ptr(cancellable), cb, data)
        });
    }

    fn modify_object_future(&self, icalcomp: &ICalComponent, mod_: ffi::ECalObjModType, opflags: ffi::ECalOperationFlags) -> BoxFuture<()> {
        let icalcomp = icalcomp.clone();
        future_of!(self.as_ref(), (), |o, c, cb| o.modify_object(&icalcomp, mod_, opflags, Some(c), cb))
    }

    fn remove_object<F: FnOnce(AsyncResult<()>) + 'static>(
        &self,
        uid: &str,
        rid: Option<&str>,
        mod_: ffi::ECalObjModType,
        opflags: ffi::ECalOperationFlags,
        cancellable: Option<&gio::Cancellable>,
        callback: F,
    ) {
        unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<()> {
            let mut e = ptr::null_mut();
            unsafe { ffi::e_cal_client_remove_object_finish(s as *mut _, r, &mut e) };
            error_or(e, || ())
        }
        let obj = self.as_ref().to_glib_none().0;
        run_async(callback, finish, |cb, data| unsafe {
            ffi::e_cal_client_remove_object(
                obj,
                uid.to_glib_none().0,
                rid.to_glib_none().0,
                mod_,
                opflags,
                cancellable_ptr(cancellable),
                cb,
                data,
            )
        });
    }

    fn remove_object_future(&self, uid: &str, rid: Option<&str>, mod_: ffi::ECalObjModType, opflags: ffi::ECalOperationFlags) -> BoxFuture<()> {
        let uid = uid.to_owned();
        let rid = rid.map(str::to_owned);
        future_of!(self.as_ref(), (), |o, c, cb| o.remove_object(&uid, rid.as_deref(), mod_, opflags, Some(c), cb))
    }

    fn create_object_sync(
        &self,
        icalcomp: &ICalComponent,
        opflags: ffi::ECalOperationFlags,
        cancellable: Option<&gio::Cancellable>,
    ) -> AsyncResult<Option<glib::GString>> {
        unsafe {
            let mut e = ptr::null_mut();
            let mut uid: *mut c_char = ptr::null_mut();
            let comp: *const ffi::ICalComponent = icalcomp.to_glib_none().0;
            ffi::e_cal_client_create_object_sync(
                self.as_ref().to_glib_none().0,
                comp as *mut _,
                opflags,
                &mut uid,
                cancellable_ptr(cancellable),
                &mut e,
            );
            error_or(e, || from_glib_full(uid))
        }
    }

    fn create_objects_sync(
        &self,
        icalcomps: &[ICalComponent],
        opflags: ffi::ECalOperationFlags,
        cancellable: Option<&gio::Cancellable>,
    ) -> AsyncResult<Vec<glib::GString>> {
        unsafe {
            let mut e = ptr::null_mut();
            let mut uids: *mut glib::ffi::GSList = ptr::null_mut();
            let list = slist_of::<_, ffi::ICalComponent>(icalcomps);
            ffi::e_cal_client_create_objects_sync(
                self.as_ref().to_glib_none().0,
                list,
                opflags,
                &mut uids,
                cancellable_ptr(cancellable),
                &mut e,
            );
            glib::ffi::g_slist_free(list);
            error_or(e, || FromGlibPtrContainer::from_glib_full(uids))
        }
    }

    fn get_object_list_sync(&self, sexp: &str, cancellable: Option<&gio::Cancellable>) -> AsyncResult<Vec<ICalComponent>> {
        unsafe {
            let mut e = ptr::null_mut();
            let mut out: *mut glib::ffi::GSList = ptr::null_mut();
            ffi::e_cal_client_get_object_list_sync(
                self.as_ref().to_glib_none().0,
                sexp.to_glib_none().0,
                &mut out,
                cancellable_ptr(cancellable),
                &mut e,
            );
            error_or(e, || FromGlibPtrContainer::from_glib_full(out))
        }
    }

    fn get_object_sync(&self, uid: &str, rid: Option<&str>, cancellable: Option<&gio::Cancellable>) -> AsyncResult<ICalComponent> {
        unsafe {
            let mut e = ptr::null_mut();
            let mut out: *mut ffi::ICalComponent = ptr::null_mut();
            ffi::e_cal_client_get_object_sync(
                self.as_ref().to_glib_none().0,
                uid.to_glib_none().0,
                rid.to_glib_none().0,
                &mut out,
                cancellable_ptr(cancellable),
                &mut e,
            );
            error_or(e, || from_glib_full(out))
        }
    }

    fn get_timezone_sync(&self, tzid: &str, cancellable: Option<&gio::Cancellable>) -> AsyncResult<ICalTimezone> {
        unsafe {
            let mut e = ptr::null_mut();
            let mut out: *mut ffi::ICalTimezone = ptr::null_mut();
            ffi::e_cal_client_get_timezone_sync(
                self.as_ref().to_glib_none().0,
                tzid.to_glib_none().0,
                &mut out,
                cancellable_ptr(cancellable),
                &mut e,
            );
            // out_zone is transfer none: the client owns the timezone
            error_or(e, || from_glib_none(out))
        }
    }

    fn get_view_sync(&self, sexp: &str, cancellable: Option<&gio::Cancellable>) -> AsyncResult<ECalClientView> {
        unsafe {
            let mut e = ptr::null_mut();
            let mut out: *mut ffi::ECalClientView = ptr::null_mut();
            ffi::e_cal_client_get_view_sync(
                self.as_ref().to_glib_none().0,
                sexp.to_glib_none().0,
                &mut out,
                cancellable_ptr(cancellable),
                &mut e,
            );
            error_or(e, || from_glib_full(out))
        }
    }

    /// Calls `cb(icomp, instance_start, instance_end)` for every instance; return `false` to stop.
    fn generate_instances_for_object_sync<F: FnMut(&ICalComponent, &ICalTime, &ICalTime) -> bool>(
        &self,
        icalcomp: &ICalComponent,
        start: i64,
        end: i64,
        cancellable: Option<&gio::Cancellable>,
        mut cb: F,
    ) {
        unsafe extern "C" fn trampoline<F: FnMut(&ICalComponent, &ICalTime, &ICalTime) -> bool>(
            icomp: *mut ffi::ICalComponent,
            istart: *mut ffi::ICalTime,
            iend: *mut ffi::ICalTime,
            user_data: glib::ffi::gpointer,
            _cancellable: *mut gio::ffi::GCancellable,
            _error: *mut *mut glib::ffi::GError,
        ) -> glib::ffi::gboolean {
            unsafe {
                let f = &mut *(user_data as *mut F);
                let icomp: Borrowed<ICalComponent> = from_glib_borrow(icomp);
                let istart: Borrowed<ICalTime> = from_glib_borrow(istart);
                let iend: Borrowed<ICalTime> = from_glib_borrow(iend);
                f(&icomp, &istart, &iend).into_glib()
            }
        }
        unsafe {
            let comp: *const ffi::ICalComponent = icalcomp.to_glib_none().0;
            ffi::e_cal_client_generate_instances_for_object_sync(
                self.as_ref().to_glib_none().0,
                comp as *mut _,
                start as _,
                end as _,
                cancellable_ptr(cancellable),
                Some(trampoline::<F>),
                &mut cb as *mut F as glib::ffi::gpointer,
            );
        }
    }
}
impl<O: IsA<ECalClient>> ECalClientExtManual for O {}

// ------------------------------------------------------------------ ECalComponent

pub trait ECalComponentExtManual: IsA<ECalComponent> + 'static {
    fn set_descriptions(&self, texts: &[ECalComponentText]) {
        unsafe {
            let list = slist_of::<_, ffi::ECalComponentText>(texts);
            ffi::e_cal_component_set_descriptions(self.as_ref().to_glib_none().0, list);
            if !list.is_null() {
                glib::ffi::g_slist_free(list);
            }
        }
    }

    fn set_rrules(&self, rules: &[ICalRecurrence]) {
        unsafe {
            let list = slist_of::<_, ffi::ICalRecurrence>(rules);
            ffi::e_cal_component_set_rrules(self.as_ref().to_glib_none().0, list);
            if !list.is_null() {
                glib::ffi::g_slist_free(list);
            }
        }
    }
}
impl<O: IsA<ECalComponent>> ECalComponentExtManual for O {}

impl ECalComponentDateTime {
    /// Takes ownership of `value` and `tzid`, like the C function.
    pub fn new_take(value: ICalTime, tzid: Option<&str>) -> ECalComponentDateTime {
        unsafe {
            from_glib_full(ffi::e_cal_component_datetime_new_take(
                IntoGlibPtr::<*mut ffi::ICalTime>::into_glib_ptr(value),
                tzid.to_glib_full(),
            ))
        }
    }
}

// ------------------------------------------------------------------ ENamedParameters

pub struct ENamedParameters(ptr::NonNull<ffi::ENamedParameters>);

impl ENamedParameters {
    pub fn new() -> Self {
        unsafe { Self(ptr::NonNull::new(ffi::e_named_parameters_new()).unwrap()) }
    }
    pub fn set(&self, name: &str, value: Option<&str>) {
        unsafe { ffi::e_named_parameters_set(self.0.as_ptr(), name.to_glib_none().0, value.to_glib_none().0) }
    }
    pub fn as_ptr(&self) -> *mut ffi::ENamedParameters {
        self.0.as_ptr()
    }
}

impl Default for ENamedParameters {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ENamedParameters {
    fn drop(&mut self) {
        unsafe { ffi::e_named_parameters_free(self.0.as_ptr()) }
    }
}

// ------------------------------------------------------------------ ESource

pub struct CredentialsRequiredArguments {
    pub reason: ffi::ESourceCredentialsReason,
    pub certificate_pem: Option<glib::GString>,
    pub certificate_errors: gio::TlsCertificateFlags,
    pub op_error: Option<glib::Error>,
}

pub trait ESourceExtManual: IsA<ESource> + 'static {
    /// `e_source_get_extension`; `T` is the extension class matching `name`.
    fn get_extension<T: IsA<ESourceExtension> + IsA<glib::Object>>(&self, name: &str) -> T {
        unsafe {
            let p = ffi::e_source_get_extension(self.as_ref().to_glib_none().0, name.to_glib_none().0);
            let obj: glib::Object = from_glib_none(p as *mut glib::gobject_ffi::GObject);
            obj.downcast().expect("unexpected extension type")
        }
    }

    fn write<F: FnOnce(AsyncResult<()>) + 'static>(&self, cancellable: Option<&gio::Cancellable>, callback: F) {
        unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<()> {
            let mut e = ptr::null_mut();
            unsafe { ffi::e_source_write_finish(s as *mut _, r, &mut e) };
            error_or(e, || ())
        }
        let obj = self.as_ref().to_glib_none().0;
        run_async(callback, finish, |cb, data| unsafe { ffi::e_source_write(obj, cancellable_ptr(cancellable), cb, data) });
    }

    fn write_future(&self) -> BoxFuture<()> {
        future_of!(self.as_ref(), (), |o, c, cb| o.write(Some(c), cb))
    }

    fn invoke_authenticate<F: FnOnce(AsyncResult<()>) + 'static>(
        &self,
        credentials: Option<&ENamedParameters>,
        cancellable: Option<&gio::Cancellable>,
        callback: F,
    ) {
        unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<()> {
            let mut e = ptr::null_mut();
            unsafe { ffi::e_source_invoke_authenticate_finish(s as *mut _, r, &mut e) };
            error_or(e, || ())
        }
        let obj = self.as_ref().to_glib_none().0;
        let creds = credentials.map_or(ptr::null_mut(), |c| c.as_ptr());
        run_async(callback, finish, |cb, data| unsafe {
            ffi::e_source_invoke_authenticate(obj, creds, cancellable_ptr(cancellable), cb, data)
        });
    }

    fn get_last_credentials_required_arguments<F: FnOnce(AsyncResult<CredentialsRequiredArguments>) + 'static>(
        &self,
        cancellable: Option<&gio::Cancellable>,
        callback: F,
    ) {
        unsafe fn finish(
            s: *mut glib::gobject_ffi::GObject,
            r: *mut gio::ffi::GAsyncResult,
        ) -> AsyncResult<CredentialsRequiredArguments> {
            unsafe {
                let mut e = ptr::null_mut();
                let mut reason = 0;
                let mut pem: *mut c_char = ptr::null_mut();
                let mut flags = 0;
                let mut op_error = ptr::null_mut();
                ffi::e_source_get_last_credentials_required_arguments_finish(
                    s as *mut _,
                    r,
                    &mut reason,
                    &mut pem,
                    &mut flags,
                    &mut op_error,
                    &mut e,
                );
                error_or(e, || CredentialsRequiredArguments {
                    reason,
                    certificate_pem: from_glib_full(pem),
                    certificate_errors: from_glib(flags),
                    op_error: if op_error.is_null() { None } else { Some(from_glib_full(op_error)) },
                })
            }
        }
        let obj = self.as_ref().to_glib_none().0;
        run_async(callback, finish, |cb, data| unsafe {
            ffi::e_source_get_last_credentials_required_arguments(obj, cancellable_ptr(cancellable), cb, data)
        });
    }
}
impl<O: IsA<ESource>> ESourceExtManual for O {}

impl ESource {
    /// `e_source_new (NULL, NULL, &error)`: a new scratch source.
    pub fn new_scratch() -> Result<ESource, glib::Error> {
        unsafe {
            let mut e = ptr::null_mut();
            let s = ffi::e_source_new(ptr::null_mut(), ptr::null_mut(), &mut e);
            error_or(e, || from_glib_full(s))
        }
    }

    pub fn new_with_uid(uid: &str) -> Result<ESource, glib::Error> {
        unsafe {
            let mut e = ptr::null_mut();
            let s = ffi::e_source_new_with_uid(uid.to_glib_none().0, ptr::null_mut(), &mut e);
            error_or(e, || from_glib_full(s))
        }
    }
}

pub trait ESourceRegistryExtManual: IsA<ESourceRegistry> + 'static {
    fn commit_source<F: FnOnce(AsyncResult<()>) + 'static>(
        &self,
        source: &impl IsA<ESource>,
        cancellable: Option<&gio::Cancellable>,
        callback: F,
    ) {
        unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<()> {
            let mut e = ptr::null_mut();
            unsafe { ffi::e_source_registry_commit_source_finish(s as *mut _, r, &mut e) };
            error_or(e, || ())
        }
        let obj = self.as_ref().to_glib_none().0;
        let src = source.as_ref().to_glib_none().0;
        run_async(callback, finish, |cb, data| unsafe {
            ffi::e_source_registry_commit_source(obj, src, cancellable_ptr(cancellable), cb, data)
        });
    }

    fn commit_source_future(&self, source: &impl IsA<ESource>) -> BoxFuture<()> {
        let source = source.as_ref().clone();
        future_of!(self.as_ref(), (), |o, c, cb| o.commit_source(&source, Some(c), cb))
    }

    fn refresh_backend<F: FnOnce(AsyncResult<()>) + 'static>(
        &self,
        source_uid: &str,
        cancellable: Option<&gio::Cancellable>,
        callback: F,
    ) {
        unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<()> {
            let mut e = ptr::null_mut();
            unsafe { ffi::e_source_registry_refresh_backend_finish(s as *mut _, r, &mut e) };
            error_or(e, || ())
        }
        let obj = self.as_ref().to_glib_none().0;
        run_async(callback, finish, |cb, data| unsafe {
            ffi::e_source_registry_refresh_backend(obj, source_uid.to_glib_none().0, cancellable_ptr(cancellable), cb, data)
        });
    }
}
impl<O: IsA<ESourceRegistry>> ESourceRegistryExtManual for O {}

pub trait ESourceWebdavExtManual: IsA<ESourceWebdav> + 'static {
    fn dup_uri(&self) -> Option<glib::Uri> {
        unsafe { from_glib_full(ffi::e_source_webdav_dup_uri(self.as_ref().to_glib_none().0)) }
    }
    fn set_uri(&self, uri: Option<&glib::Uri>) {
        unsafe {
            let p: *const glib::ffi::GUri = uri.to_glib_none().0;
            ffi::e_source_webdav_set_uri(self.as_ref().to_glib_none().0, p as *mut _)
        }
    }
}
impl<O: IsA<ESourceWebdav>> ESourceWebdavExtManual for O {}

// ------------------------------------------------------------------ trust prompt

pub fn e_trust_prompt_run_for_source<F: FnOnce(AsyncResult<ffi::ETrustPromptResponse>) + 'static>(
    parent: Option<&impl IsA<gtk::Window>>,
    source: &impl IsA<ESource>,
    certificate_pem: Option<&str>,
    certificate_errors: gio::TlsCertificateFlags,
    error_text: Option<&str>,
    allow_source_save: bool,
    cancellable: Option<&gio::Cancellable>,
    callback: F,
) {
    unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<ffi::ETrustPromptResponse> {
        let mut e = ptr::null_mut();
        let mut response = ffi::E_TRUST_PROMPT_RESPONSE_UNKNOWN;
        unsafe { ffi::e_trust_prompt_run_for_source_finish(s as *mut _, r, &mut response, &mut e) };
        error_or(e, || response)
    }
    let parent: *mut gtk::ffi::GtkWindow = parent.map_or(ptr::null_mut(), |p| p.as_ref().to_glib_none().0);
    let src = source.as_ref().to_glib_none().0;
    run_async(callback, finish, |cb, data| unsafe {
        ffi::e_trust_prompt_run_for_source(
            parent,
            src,
            certificate_pem.to_glib_none().0,
            certificate_errors.into_glib(),
            error_text.to_glib_none().0,
            allow_source_save.into_glib(),
            cancellable_ptr(cancellable),
            cb,
            data,
        )
    });
}

// ------------------------------------------------------------------ WebDAV discovery

#[repr(C)]
struct EWebDAVDiscoveredSourceRaw {
    href: *mut c_char,
    supports: u32,
    display_name: *mut c_char,
    description: *mut c_char,
    color: *mut c_char,
    order: u32,
}

#[derive(Debug, Clone)]
pub struct DiscoveredSource {
    pub href: Option<String>,
    pub supports: u32,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub color: Option<String>,
    pub order: u32,
}

#[derive(Debug, Default)]
pub struct DiscoverResult {
    pub sources: Vec<DiscoveredSource>,
    pub calendar_user_addresses: Vec<String>,
}

#[derive(Debug)]
pub struct DiscoverError {
    pub error: glib::Error,
    pub certificate_pem: Option<String>,
    pub certificate_errors: gio::TlsCertificateFlags,
}

pub fn e_webdav_discover_sources_sync(
    source: &impl IsA<ESource>,
    url_use_path: Option<&str>,
    only_supports: u32,
    credentials: Option<&ENamedParameters>,
    cancellable: Option<&gio::Cancellable>,
) -> Result<DiscoverResult, DiscoverError> {
    unsafe {
        let mut e = ptr::null_mut();
        let mut pem: *mut c_char = ptr::null_mut();
        let mut cert_errors = 0;
        let mut sources: *mut glib::ffi::GSList = ptr::null_mut();
        let mut addresses: *mut glib::ffi::GSList = ptr::null_mut();
        ffi::e_webdav_discover_sources_sync(
            source.as_ref().to_glib_none().0,
            url_use_path.to_glib_none().0,
            only_supports,
            credentials.map_or(ptr::null_mut(), |c| c.as_ptr()),
            &mut pem,
            &mut cert_errors,
            &mut sources,
            &mut addresses,
            cancellable_ptr(cancellable),
            &mut e,
        );
        let pem: Option<String> = Option::<glib::GString>::from_glib_full(pem).map(Into::into);
        if !e.is_null() {
            return Err(DiscoverError { error: from_glib_full(e), certificate_pem: pem, certificate_errors: from_glib(cert_errors) });
        }
        let opt = |p: *mut c_char| -> Option<String> { Option::<glib::GString>::from_glib_none(p).map(Into::into) };
        let mut result = DiscoverResult::default();
        let mut l = sources;
        while !l.is_null() {
            let raw = &*((*l).data as *const EWebDAVDiscoveredSourceRaw);
            result.sources.push(DiscoveredSource {
                href: opt(raw.href),
                supports: raw.supports,
                display_name: opt(raw.display_name),
                description: opt(raw.description),
                color: opt(raw.color),
                order: raw.order,
            });
            l = (*l).next;
        }
        if !sources.is_null() {
            ffi::e_webdav_discover_free_discovered_sources(sources);
        }
        let addrs: Vec<glib::GString> = FromGlibPtrContainer::from_glib_full(addresses);
        result.calendar_user_addresses = addrs.into_iter().map(Into::into).collect();
        Ok(result)
    }
}

// ------------------------------------------------------------------ misc utilities

/// `SoupURIComponent` values for `e_util_change_uri_component`.
pub const SOUP_URI_SCHEME: c_int = 1;
pub const SOUP_URI_USER: c_int = 2;
pub const SOUP_URI_PASSWORD: c_int = 3;
pub const SOUP_URI_HOST: c_int = 5;
pub const SOUP_URI_PORT: c_int = 6;
pub const SOUP_URI_PATH: c_int = 7;

pub fn e_util_change_uri_component(uri: &mut glib::Uri, component: c_int, value: Option<&str>) {
    unsafe {
        let mut p: *mut glib::ffi::GUri = uri.to_glib_full();
        ffi::e_util_change_uri_component(&mut p, component, value.to_glib_none().0);
        *uri = from_glib_full(p);
    }
}

/// Parses a date and time like `e_time_parse_date_and_time`; returns a broken-down time
/// (year, month 1-12, day, hour, minute, second) when the status is `E_TIME_PARSE_OK`.
pub fn e_time_parse_date_and_time(value: &str) -> Option<(i32, i32, i32, i32, i32, i32)> {
    #[repr(C)]
    #[derive(Default)]
    struct Tm {
        sec: c_int,
        min: c_int,
        hour: c_int,
        mday: c_int,
        mon: c_int,
        year: c_int,
        wday: c_int,
        yday: c_int,
        isdst: c_int,
        gmtoff: std::os::raw::c_long,
        zone: usize,
    }
    let mut tm = Tm::default();
    let status = unsafe { ffi::e_time_parse_date_and_time(value.to_glib_none().0, &mut tm as *mut Tm as *mut _) };
    (status == ffi::E_TIME_PARSE_OK).then(|| (tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min, tm.sec))
}

// ------------------------------------------------------------------ libical

pub trait ICalComponentExtManual: IsA<ICalComponent> + 'static {
    fn foreach_tzid<F: FnMut(&ICalParameter)>(&self, mut f: F) {
        unsafe extern "C" fn trampoline<F: FnMut(&ICalParameter)>(param: *mut ffi::ICalParameter, data: glib::ffi::gpointer) {
            unsafe {
                let f = &mut *(data as *mut F);
                let p: Borrowed<ICalParameter> = from_glib_borrow(param);
                f(&p);
            }
        }
        unsafe {
            ffi::i_cal_component_foreach_tzid(
                self.as_ref().to_glib_none().0,
                Some(trampoline::<F>),
                &mut f as *mut F as glib::ffi::gpointer,
            )
        }
    }
}
impl<O: IsA<ICalComponent>> ICalComponentExtManual for O {}

pub trait ICalTimezoneExtManual: IsA<ICalTimezone> + 'static {
    /// Returns (utc offset in seconds, is_daylight).
    fn get_utc_offset(&self, tt: Option<&ICalTime>) -> (i32, bool) {
        unsafe {
            let mut is_daylight = 0;
            let t: *const ffi::ICalTime = tt.to_glib_none().0;
            let off = ffi::i_cal_timezone_get_utc_offset(self.as_ref().to_glib_none().0, t as *mut _, &mut is_daylight);
            (off, is_daylight != 0)
        }
    }
}
impl<O: IsA<ICalTimezone>> ICalTimezoneExtManual for O {}

// ------------------------------------------------------------------ libical 3 and 4 differences
// build.rs sets cfg(libical4) from the installed libical-glib version.

pub type ICalErrorEnum = c_int;
pub const I_CAL_NO_ERROR: ICalErrorEnum = 0;
pub const I_CAL_BADARG_ERROR: ICalErrorEnum = 1;
pub const I_CAL_NEWFAILED_ERROR: ICalErrorEnum = 2;
pub const I_CAL_ALLOCATION_ERROR: ICalErrorEnum = 3;
// libical 4 put I_CAL_THREADING_ERROR at 4 and moved the rest up by one
const ERROR_SHIFT: ICalErrorEnum = cfg!(libical4) as ICalErrorEnum;
pub const I_CAL_MALFORMEDDATA_ERROR: ICalErrorEnum = 4 + ERROR_SHIFT;
pub const I_CAL_PARSE_ERROR: ICalErrorEnum = 5 + ERROR_SHIFT;
pub const I_CAL_INTERNAL_ERROR: ICalErrorEnum = 6 + ERROR_SHIFT;
pub const I_CAL_FILE_ERROR: ICalErrorEnum = 7 + ERROR_SHIFT;
pub const I_CAL_USAGE_ERROR: ICalErrorEnum = 8 + ERROR_SHIFT;
pub const I_CAL_UNIMPLEMENTED_ERROR: ICalErrorEnum = 9 + ERROR_SHIFT;
pub const I_CAL_UNKNOWN_ERROR: ICalErrorEnum = 10 + ERROR_SHIFT;

mod ical_ffi {
    use super::*;

    #[cfg(not(libical4))]
    unsafe extern "C" {
        pub fn i_cal_errno_return() -> ICalErrorEnum;
        pub fn i_cal_recurrence_get_by_day(recur: *mut ffi::ICalRecurrence, index: c_uint) -> i16;
        pub fn i_cal_recurrence_set_by_day(recur: *mut ffi::ICalRecurrence, index: c_uint, value: i16);
    }

    #[cfg(libical4)]
    pub const I_CAL_BY_DAY: c_int = 4;
    #[cfg(libical4)]
    pub const I_CAL_RECURRENCE_ARRAY_MAX: i16 = 0x7f7f;
    #[cfg(libical4)]
    unsafe extern "C" {
        pub fn i_cal_error_icalerrno() -> ICalErrorEnum;
        pub fn i_cal_recurrence_get_by_array_size(recur: *mut ffi::ICalRecurrence, byrule: c_int) -> c_uint;
        pub fn i_cal_recurrence_get_by(recur: *mut ffi::ICalRecurrence, byrule: c_int, index: c_uint) -> i16;
        pub fn i_cal_recurrence_set_by(recur: *mut ffi::ICalRecurrence, byrule: c_int, index: c_uint, value: i16);
    }
}

/// `i_cal_errno_return` in libical 3, `i_cal_error_icalerrno` in libical 4.
pub fn i_cal_errno_return() -> ICalErrorEnum {
    #[cfg(not(libical4))]
    unsafe {
        ical_ffi::i_cal_errno_return()
    }
    #[cfg(libical4)]
    unsafe {
        ical_ffi::i_cal_error_icalerrno()
    }
}

pub trait ICalRecurrenceExtManual: IsA<ICalRecurrence> + 'static {
    /// Past the last entry this is `I_CAL_RECURRENCE_ARRAY_MAX` (0x7f7f) with both versions.
    fn get_by_day(&self, index: c_uint) -> i16 {
        let recur = self.as_ref().to_glib_none().0;
        #[cfg(not(libical4))]
        unsafe {
            ical_ffi::i_cal_recurrence_get_by_day(recur, index)
        }
        // libical 4 sizes the array to its entries and logs a critical past the end
        #[cfg(libical4)]
        unsafe {
            if index < ical_ffi::i_cal_recurrence_get_by_array_size(recur, ical_ffi::I_CAL_BY_DAY) {
                ical_ffi::i_cal_recurrence_get_by(recur, ical_ffi::I_CAL_BY_DAY, index)
            } else {
                ical_ffi::I_CAL_RECURRENCE_ARRAY_MAX
            }
        }
    }

    fn set_by_day(&self, index: c_uint, value: i16) {
        let recur = self.as_ref().to_glib_none().0;
        #[cfg(not(libical4))]
        unsafe {
            ical_ffi::i_cal_recurrence_set_by_day(recur, index, value)
        }
        #[cfg(libical4)]
        unsafe {
            ical_ffi::i_cal_recurrence_set_by(recur, ical_ffi::I_CAL_BY_DAY, index, value)
        }
    }
}
impl<O: IsA<ICalRecurrence>> ICalRecurrenceExtManual for O {}

// ------------------------------------------------------------------ geoclue

impl GClueSimple {
    pub fn new<F: FnOnce(AsyncResult<GClueSimple>) + 'static>(
        desktop_id: &str,
        accuracy_level: ffi::GClueAccuracyLevel,
        cancellable: Option<&gio::Cancellable>,
        callback: F,
    ) {
        unsafe fn finish(_s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<GClueSimple> {
            let mut e = ptr::null_mut();
            let s = unsafe { ffi::gclue_simple_new_finish(r, &mut e) };
            error_or(e, || unsafe { from_glib_full(s) })
        }
        run_async(callback, finish, |cb, data| unsafe {
            ffi::gclue_simple_new(desktop_id.to_glib_none().0, accuracy_level, cancellable_ptr(cancellable), cb, data)
        });
    }
}

pub trait GClueClientExtManual: IsA<GClueClient> + 'static {
    fn call_stop<F: FnOnce(AsyncResult<()>) + 'static>(&self, cancellable: Option<&gio::Cancellable>, callback: F) {
        unsafe fn finish(s: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult) -> AsyncResult<()> {
            let mut e = ptr::null_mut();
            unsafe { ffi::gclue_client_call_stop_finish(s as *mut _, r, &mut e) };
            error_or(e, || ())
        }
        let obj = self.as_ref().to_glib_none().0;
        run_async(callback, finish, |cb, data| unsafe { ffi::gclue_client_call_stop(obj, cancellable_ptr(cancellable), cb, data) });
    }
}
impl<O: IsA<GClueClient>> GClueClientExtManual for O {}

// ------------------------------------------------------------------ thread hand-off

/// Moves a value to another thread that becomes its only user, as the C code does with
/// GTask threads and the calendar monitor thread. GObject reference counting is atomic;
/// the sender must not touch the value (or clones of it) while the receiver uses it.
pub struct Handoff<T>(T);

// SAFETY: see the type documentation; the caller guarantees exclusive use after the move.
unsafe impl<T> Send for Handoff<T> {}

impl<T> Handoff<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }
    pub fn into_inner(self) -> T {
        self.0
    }
}

// ------------------------------------------------------------------ signals

use glib::signal::{SignalHandlerId, connect_raw};
use std::mem::transmute;

unsafe fn slist_borrow<T: glib::translate::FromGlibPtrNone<*mut P>, P: 'static>(list: *const glib::ffi::GSList) -> Vec<T> {
    let mut out = Vec::new();
    let mut l = list;
    while !l.is_null() {
        unsafe {
            out.push(from_glib_none((*l).data as *mut P));
            l = (*l).next;
        }
    }
    out
}

unsafe fn connect_boxed<F>(obj: *mut glib::gobject_ffi::GObject, signal: &[u8], trampoline: glib::ffi::gpointer, f: F) -> SignalHandlerId {
    unsafe {
        let f: Box<F> = Box::new(f);
        connect_raw(obj, signal.as_ptr() as *const _, Some(transmute::<glib::ffi::gpointer, unsafe extern "C" fn()>(trampoline)), Box::into_raw(f))
    }
}

/// Signals of `ECalClientView`. Callbacks run in the thread-default main context of the
/// thread that created the view, so connect from that thread.
pub trait ECalClientViewExtManual: IsA<ECalClientView> + 'static {
    fn connect_objects_added<F: Fn(&ECalClientView, &[ICalComponent]) + 'static>(&self, f: F) -> SignalHandlerId {
        connect_objects(self.as_ref(), b"objects-added\0", f)
    }

    fn connect_objects_modified<F: Fn(&ECalClientView, &[ICalComponent]) + 'static>(&self, f: F) -> SignalHandlerId {
        connect_objects(self.as_ref(), b"objects-modified\0", f)
    }

    fn connect_objects_removed<F: Fn(&ECalClientView, &[ECalComponentId]) + 'static>(&self, f: F) -> SignalHandlerId {
        unsafe extern "C" fn trampoline<F: Fn(&ECalClientView, &[ECalComponentId]) + 'static>(
            this: *mut ffi::ECalClientView,
            list: *const glib::ffi::GSList,
            f: glib::ffi::gpointer,
        ) {
            unsafe {
                let f = &*(f as *const F);
                let ids: Vec<ECalComponentId> = slist_borrow::<ECalComponentId, ffi::ECalComponentId>(list);
                f(&from_glib_borrow(this), &ids)
            }
        }
        unsafe {
            connect_boxed(self.as_ref().as_ptr() as *mut _, b"objects-removed\0", trampoline::<F> as glib::ffi::gpointer, f)
        }
    }

    fn connect_complete<F: Fn(&ECalClientView, Option<&glib::Error>) + 'static>(&self, f: F) -> SignalHandlerId {
        unsafe extern "C" fn trampoline<F: Fn(&ECalClientView, Option<&glib::Error>) + 'static>(
            this: *mut ffi::ECalClientView,
            error: *const glib::ffi::GError,
            f: glib::ffi::gpointer,
        ) {
            unsafe {
                let f = &*(f as *const F);
                let err: Option<Borrowed<glib::Error>> =
                    if error.is_null() { None } else { Some(from_glib_borrow(error as *mut glib::ffi::GError)) };
                f(&from_glib_borrow(this), err.as_deref())
            }
        }
        unsafe { connect_boxed(self.as_ref().as_ptr() as *mut _, b"complete\0", trampoline::<F> as glib::ffi::gpointer, f) }
    }
}
impl<O: IsA<ECalClientView>> ECalClientViewExtManual for O {}

fn connect_objects<F: Fn(&ECalClientView, &[ICalComponent]) + 'static>(view: &ECalClientView, signal: &[u8], f: F) -> SignalHandlerId {
    unsafe extern "C" fn trampoline<F: Fn(&ECalClientView, &[ICalComponent]) + 'static>(
        this: *mut ffi::ECalClientView,
        list: *const glib::ffi::GSList,
        f: glib::ffi::gpointer,
    ) {
        unsafe {
            let f = &*(f as *const F);
            let comps: Vec<ICalComponent> = slist_borrow::<ICalComponent, ffi::ICalComponent>(list);
            f(&from_glib_borrow(this), &comps)
        }
    }
    unsafe { connect_boxed(view.as_ptr() as *mut _, signal, trampoline::<F> as glib::ffi::gpointer, f) }
}

/// Signals of `ESourceRegistry`.
pub trait ESourceRegistryExtSignals: IsA<ESourceRegistry> + 'static {
    fn connect_source_added<F: Fn(&ESourceRegistry, &ESource) + 'static>(&self, f: F) -> SignalHandlerId {
        connect_source_signal(self.as_ref(), b"source-added\0", f)
    }
    fn connect_source_removed<F: Fn(&ESourceRegistry, &ESource) + 'static>(&self, f: F) -> SignalHandlerId {
        connect_source_signal(self.as_ref(), b"source-removed\0", f)
    }
    fn connect_source_changed<F: Fn(&ESourceRegistry, &ESource) + 'static>(&self, f: F) -> SignalHandlerId {
        connect_source_signal(self.as_ref(), b"source-changed\0", f)
    }

    /// `credentials-required (source, reason, certificate_pem, certificate_errors, op_error)`
    fn connect_credentials_required<
        F: Fn(&ESourceRegistry, &ESource, ffi::ESourceCredentialsReason, Option<&str>, gio::TlsCertificateFlags, Option<&glib::Error>)
            + 'static,
    >(
        &self,
        f: F,
    ) -> SignalHandlerId {
        unsafe extern "C" fn trampoline<
            F: Fn(&ESourceRegistry, &ESource, ffi::ESourceCredentialsReason, Option<&str>, gio::TlsCertificateFlags, Option<&glib::Error>)
                + 'static,
        >(
            this: *mut ffi::ESourceRegistry,
            source: *mut ffi::ESource,
            reason: ffi::ESourceCredentialsReason,
            pem: *const c_char,
            cert_errors: gio::ffi::GTlsCertificateFlags,
            op_error: *const glib::ffi::GError,
            f: glib::ffi::gpointer,
        ) {
            unsafe {
                let f = &*(f as *const F);
                let pem: Option<glib::GString> = from_glib_none(pem);
                let err: Option<Borrowed<glib::Error>> =
                    if op_error.is_null() { None } else { Some(from_glib_borrow(op_error as *mut glib::ffi::GError)) };
                f(&from_glib_borrow(this), &from_glib_borrow(source), reason, pem.as_deref(), from_glib(cert_errors), err.as_deref())
            }
        }
        unsafe {
            connect_boxed(self.as_ref().as_ptr() as *mut _, b"credentials-required\0", trampoline::<F> as glib::ffi::gpointer, f)
        }
    }
}
impl<O: IsA<ESourceRegistry>> ESourceRegistryExtSignals for O {}

fn connect_source_signal<F: Fn(&ESourceRegistry, &ESource) + 'static>(registry: &ESourceRegistry, signal: &[u8], f: F) -> SignalHandlerId {
    unsafe extern "C" fn trampoline<F: Fn(&ESourceRegistry, &ESource) + 'static>(
        this: *mut ffi::ESourceRegistry,
        source: *mut ffi::ESource,
        f: glib::ffi::gpointer,
    ) {
        unsafe {
            let f = &*(f as *const F);
            f(&from_glib_borrow(this), &from_glib_borrow(source))
        }
    }
    unsafe { connect_boxed(registry.as_ptr() as *mut _, signal, trampoline::<F> as glib::ffi::gpointer, f) }
}
