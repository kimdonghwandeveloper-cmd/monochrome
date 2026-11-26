//! Windows에서 에이전트가 시작한 셸 프로세스도 함께 정리한다.
#[cfg(windows)]
mod windows {
    use std::{
        io,
        mem::size_of,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    };
    use windows_sys::Win32::{Foundation::HANDLE, System::JobObjects::*};

    /// 핸들이 닫힐 때 소속 자식 프로세스를 모두 종료하는 Job
    pub struct ProcessGroup {
        _handle: OwnedHandle,
    }
    impl ProcessGroup {
        /// 실행한 CLI를 전용 Job에 넣는다. 실패하면 호출자가 실행을 중단한다.
        pub fn attach(child: &tokio::process::Child) -> io::Result<Self> {
            // SAFETY: 반환된 Job 핸들을 OwnedHandle로 단 한 번 소유한다.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let handle = unsafe { OwnedHandle::from_raw_handle(job) };
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: 유효한 핸들과 구조체 주소·크기를 API에 전달한다.
            if unsafe {
                SetInformationJobObject(
                    handle.as_raw_handle() as HANDLE,
                    JobObjectExtendedLimitInformation,
                    &limits as *const _ as *const _,
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            let process = child
                .raw_handle()
                .ok_or_else(|| io::Error::other("CLI 프로세스 핸들이 없습니다"))?;
            // SAFETY: child가 소유한 살아 있는 프로세스 핸들을 빌려 Job에 배정한다.
            if unsafe {
                AssignProcessToJobObject(handle.as_raw_handle() as HANDLE, process as HANDLE)
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { _handle: handle })
        }
    }
}
#[cfg(windows)]
pub use windows::ProcessGroup;

#[cfg(not(windows))]
pub struct ProcessGroup;
#[cfg(not(windows))]
impl ProcessGroup {
    /// 현재 지원 대상 외 OS에서는 CLI 자체의 kill_on_drop 정리를 사용한다
    pub fn attach(_child: &tokio::process::Child) -> std::io::Result<Self> {
        Ok(Self)
    }
}
