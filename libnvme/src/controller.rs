// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::{ffi::CStr, ops::Deref, ptr::NonNull};
use thiserror::Error;

use crate::{
    controller_info::ControllerInfo,
    error::{InternalError, LibraryError},
    namespace::{NamespaceDiscovery, NamespaceDiscoveryLevel},
    util::FfiPtr,
    Nvme, NvmeError, NvmeErrorCode,
};

use libnvme_sys::nvme::*;

enum ControllerLockLevel {
    Read = NVME_LOCK_L_READ as isize,
    Write = NVME_LOCK_L_WRITE as isize,
}

enum ControllerLockFlags {
    Block = 0,
    DontBlock = NVME_LOCK_F_DONT_BLOCK as isize,
}

pub enum TryLockResult<L, T, E> {
    Ok(L),
    Locked(T),
    Err(E),
}

pub struct Controller<'a> {
    pub(crate) inner: *mut nvme_ctrl_t,
    _nvme: &'a Nvme,
}

impl<'a> Controller<'a> {
    /// Initialize a `Controller` from an instance.
    pub fn init_by_instance(
        nvme: &'a Nvme,
        instance: i32,
    ) -> Result<Self, NvmeError> {
        let mut controller = std::ptr::null_mut();
        nvme.check_result(
            unsafe {
                nvme_ctrl_init_by_instance(nvme.0, instance, &mut controller)
            },
            || format!("failed to get controller for instance {instance}"),
        )?;

        Ok(Self { inner: controller, _nvme: nvme })
    }

    pub fn get_info(&self) -> Result<ControllerInfo, NvmeControllerError> {
        let mut ctrl_info: *mut nvme_ctrl_info_t = std::ptr::null_mut();
        self.check_result(
            unsafe { nvme_ctrl_info_snap(self.inner, &mut ctrl_info) },
            || "failed to get controller info snapshot",
        )
        .map(|_| unsafe { ControllerInfo::from_raw(ctrl_info) })
    }

    fn lock_impl(
        self,
        level: ControllerLockLevel,
        flags: ControllerLockFlags,
    ) -> Result<Self, (Self, NvmeControllerError)> {
        if let Err(e) = self.check_result(
            unsafe { nvme_ctrl_lock(self.inner, level as u32, flags as u32) },
            || "failed to grab nvme controller lock",
        ) {
            return Err((self, e));
        }
        Ok(self)
    }

    pub fn read_lock(
        self,
    ) -> Result<ReadLockedController<'a>, (Self, NvmeControllerError)> {
        self.lock_impl(ControllerLockLevel::Read, ControllerLockFlags::Block)
            .map(|c| ReadLockedController { controller: Some(c) })
    }

    pub fn write_lock(
        self,
    ) -> Result<WriteLockedController<'a>, (Self, NvmeControllerError)> {
        self.lock_impl(ControllerLockLevel::Write, ControllerLockFlags::Block)
            .map(|c| WriteLockedController { controller: Some(c) })
    }

    pub fn try_read_lock(
        self,
    ) -> TryLockResult<ReadLockedController<'a>, Self, NvmeControllerError>
    {
        match self.lock_impl(
            ControllerLockLevel::Read,
            ControllerLockFlags::DontBlock,
        ) {
            Ok(c) => {
                TryLockResult::Ok(ReadLockedController { controller: Some(c) })
            }
            Err((c, nvme_error)) => match nvme_error {
                _ if nvme_error.code() == NvmeErrorCode::LockWouldBlock => {
                    TryLockResult::Locked(c)
                }
                e => TryLockResult::Err(e),
            },
        }
    }

    pub fn try_write_lock(
        self,
    ) -> TryLockResult<WriteLockedController<'a>, Self, NvmeControllerError>
    {
        match self.lock_impl(
            ControllerLockLevel::Write,
            ControllerLockFlags::DontBlock,
        ) {
            Ok(c) => {
                TryLockResult::Ok(WriteLockedController { controller: Some(c) })
            }
            Err((c, nvme_error)) => match nvme_error {
                _ if nvme_error.code() == NvmeErrorCode::LockWouldBlock => {
                    TryLockResult::Locked(c)
                }
                e => TryLockResult::Err(e),
            },
        }
    }

    pub fn namespace_discovery(
        &self,
        level: NamespaceDiscoveryLevel,
    ) -> Result<NamespaceDiscovery<'_>, NvmeControllerError> {
        NamespaceDiscovery::new(self, level)
    }
}

impl Drop for Controller<'_> {
    fn drop(&mut self) {
        unsafe { nvme_ctrl_fini(self.inner) }
    }
}

pub struct ControllerDiscovery<'a> {
    nvme: &'a Nvme,
    // From `nvme_ctrl_discover_init`, and freed on drop.
    iter: NonNull<nvme_ctrl_iter_t>,
}

impl<'a> Drop for ControllerDiscovery<'a> {
    fn drop(&mut self) {
        // SAFETY: `iter` is not used after this.
        unsafe { nvme_ctrl_discover_fini(self.iter.as_ptr()) }
    }
}

impl<'a> ControllerDiscovery<'a> {
    pub(crate) fn new(nvme: &'a Nvme) -> Result<Self, NvmeError> {
        let mut iter = std::ptr::null_mut();
        nvme.check_result(
            // SAFETY: `nvme.0` is valid for as long as `nvme` is, which
            // outlives the iterator.
            unsafe { nvme_ctrl_discover_init(nvme.0, &mut iter) },
            || "failed to init nvme controller discovery",
        )?;
        let iter = NonNull::new(iter).expect(
            "nvme_ctrl_discover_init succeeded without setting an iterator",
        );
        Ok(ControllerDiscovery { nvme, iter })
    }

    fn internal_step(&mut self) -> Result<Option<Controller<'a>>, NvmeError> {
        let mut nvme_ctr_disc: *const nvme_ctrl_disc_t = std::ptr::null();
        let state = unsafe {
            nvme_ctrl_discover_step(self.iter.as_ptr(), &mut nvme_ctr_disc)
        };
        match state {
            NVME_ITER_VALID => {
                // SAFETY: `nvme_ctr_disc` is valid until the next step.
                let di_node_t = unsafe { nvme_ctrl_disc_devi(nvme_ctr_disc) };
                let mut nvme_ctrl: *mut nvme_ctrl_t = std::ptr::null_mut();
                self.nvme
                    .check_result(
                        unsafe {
                            nvme_ctrl_init(
                                self.nvme.0,
                                di_node_t,
                                &mut nvme_ctrl,
                            )
                        },
                        || "failed to init nvme controller",
                    )
                    .map(|_| {
                        Some(Controller { inner: nvme_ctrl, _nvme: self.nvme })
                    })
            }
            NVME_ITER_DONE => Ok(None),
            NVME_ITER_ERROR => Err(self
                .nvme
                .fatal_context("failed to iterate nvme controllers")),
            invalid => unreachable!(
                "invalid nvme controller iteration state ({invalid})",
            ),
        }
    }
}

impl<'a> Iterator for ControllerDiscovery<'a> {
    type Item = Result<Controller<'a>, NvmeError>;

    fn next(&mut self) -> Option<Result<Controller<'a>, NvmeError>> {
        self.internal_step().transpose()
    }
}

#[derive(Debug, Error)]
#[error("{error}")]
pub struct NvmeControllerError {
    code: NvmeErrorCode,
    device_status_code_type: u32,
    device_status_code: u32,
    error: InternalError,
}

impl NvmeControllerError {
    pub fn code(&self) -> NvmeErrorCode {
        self.code
    }

    pub fn device_status_code_type(&self) -> u32 {
        self.device_status_code_type
    }

    pub fn device_status_code(&self) -> u32 {
        self.device_status_code
    }
}

impl<'a> LibraryError for Controller<'a> {
    type Error = NvmeControllerError;

    fn get_errmsg(&self) -> String {
        let errmsg = unsafe { nvme_ctrl_errmsg(self.inner) };
        unsafe { CStr::from_ptr(errmsg) }.to_string_lossy().to_string()
    }

    fn get_syserr(&self) -> i32 {
        unsafe { nvme_ctrl_syserr(self.inner) }
    }

    fn current_error(
        &self,
        internal: crate::error::InternalError,
    ) -> Self::Error {
        let mut device_status_code_type = 0;
        let mut device_status_code = 0;

        let raw = unsafe { nvme_ctrl_err(self.inner) };
        unsafe {
            nvme_ctrl_deverr(
                self.inner,
                &mut device_status_code_type,
                &mut device_status_code,
            )
        };

        NvmeControllerError {
            code: NvmeErrorCode::from_raw(raw),
            device_status_code_type,
            device_status_code,
            error: internal,
        }
    }
}

pub struct ReadLockedController<'a> {
    pub(crate) controller: Option<Controller<'a>>,
}

impl<'a> Drop for ReadLockedController<'a> {
    fn drop(&mut self) {
        if let Some(controller) = self.controller.take() {
            unsafe { nvme_ctrl_unlock(controller.inner) }
        }
    }
}

impl<'a> ReadLockedController<'a> {
    pub fn unlock(mut self) -> Controller<'a> {
        let controller =
            self.controller.take().expect("controller invariant violated");
        unsafe { nvme_ctrl_unlock(controller.inner) };
        controller
    }
}

impl<'a> Deref for ReadLockedController<'a> {
    type Target = Controller<'a>;

    fn deref(&self) -> &Self::Target {
        self.controller.as_ref().expect("controller is locked")
    }
}

pub struct WriteLockedController<'a> {
    pub(crate) controller: Option<Controller<'a>>,
}

impl<'a> Drop for WriteLockedController<'a> {
    fn drop(&mut self) {
        if let Some(controller) = self.controller.take() {
            unsafe { nvme_ctrl_unlock(controller.inner) }
        }
    }
}

impl<'a> WriteLockedController<'a> {
    pub fn unlock(mut self) -> Controller<'a> {
        let controller =
            self.controller.take().expect("controller invariant violated");
        unsafe { nvme_ctrl_unlock(controller.inner) };
        controller
    }

    pub fn format_request(
        &self,
    ) -> Result<FormatRequestBuilder<'_>, NvmeControllerError> {
        let controller =
            self.controller.as_ref().expect("controller is locked");
        let mut req = std::ptr::null_mut();
        controller
            .check_result(
                unsafe { nvme_format_req_init(controller.inner, &mut req) },
                || "failed to create format request",
            )
            .map(|_| FormatRequestBuilder { req, controller: self })
    }
}

impl<'a> Deref for WriteLockedController<'a> {
    type Target = Controller<'a>;

    fn deref(&self) -> &Self::Target {
        self.controller.as_ref().expect("controller is locked")
    }
}

pub struct FormatRequestBuilder<'ctrl> {
    req: *mut nvme_format_req_t,
    controller: &'ctrl WriteLockedController<'ctrl>,
}

impl<'ctrl> Drop for FormatRequestBuilder<'ctrl> {
    fn drop(&mut self) {
        unsafe { nvme_format_req_fini(self.req) }
    }
}

impl<'ctrl> FormatRequestBuilder<'ctrl> {
    pub fn set_lbaf(self, lbaf: u32) -> Result<Self, NvmeControllerError> {
        self.controller
            .check_result(
                unsafe { nvme_format_req_set_lbaf(self.req, lbaf) },
                || format!("failed to set LBA format {lbaf} on format request"),
            )
            .map(|_| self)
    }

    pub fn set_nsid(self, nsid: u32) -> Result<Self, NvmeControllerError> {
        self.controller
            .check_result(
                unsafe { nvme_format_req_set_nsid(self.req, nsid) },
                || format!("failed to set nsid {nsid} on format request"),
            )
            .map(|_| self)
    }

    pub fn set_ses(self, ses: u32) -> Result<Self, NvmeControllerError> {
        self.controller
            .check_result(
                unsafe { nvme_format_req_set_ses(self.req, ses) },
                || format!("failed to set ses {ses} on format request"),
            )
            .map(|_| self)
    }

    pub fn execute(self) -> Result<(), NvmeControllerError> {
        self.controller
            .check_result(unsafe { nvme_format_req_exec(self.req) }, || {
                "failed to execute format request"
            })
    }
}
