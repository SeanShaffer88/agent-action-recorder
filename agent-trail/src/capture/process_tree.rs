//! OS adapters for pipe ownership and process-tree lifetime.
use std::io::{self, Read};
use std::path::Path;

pub struct CapturedProcess {
    pub stdout: Option<Box<dyn Read + Send>>,
    pub stderr: Option<Box<dyn Read + Send>>,
    inner: native::Process,
}

impl CapturedProcess {
    pub fn spawn(command: &str, cwd: Option<&Path>) -> io::Result<Self> {
        native::spawn(command, cwd)
    }
    pub fn try_wait(&mut self) -> io::Result<Option<i32>> { self.inner.try_wait() }
    pub fn terminate(&mut self) { self.inner.terminate(); }
    pub fn wait(&mut self) -> io::Result<i32> { self.inner.wait() }
}

#[cfg(unix)]
mod native {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    pub struct Process { child: Child, group: u32, terminated: bool }
    impl Process {
        pub fn try_wait(&mut self) -> io::Result<Option<i32>> {
            self.child.try_wait().map(|s| s.map(|s| s.code().unwrap_or(-1)))
        }
        pub fn wait(&mut self) -> io::Result<i32> { self.child.wait().map(|s| s.code().unwrap_or(-1)) }
        pub fn terminate(&mut self) {
            if self.terminated { return; }
            self.terminated = true;
            unsafe extern "C" { fn kill(pid: i32, sig: i32) -> i32; }
            // Child is its own group leader; never signal AgentTrail's group.
            unsafe { kill(-(self.group as i32), 9); }
        }
    }
    impl Drop for Process {
        fn drop(&mut self) { self.terminate(); let _ = self.child.wait(); }
    }
    pub fn spawn(command: &str, cwd: Option<&Path>) -> io::Result<CapturedProcess> {
        let mut child = Command::new("sh").args(["-c", command])
            .process_group(0).current_dir(cwd.unwrap_or_else(|| Path::new(".")))
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let stdout = child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>);
        let stderr = child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>);
        let group = child.id();
        Ok(CapturedProcess { stdout, stderr, inner: Process { child, group, terminated: false } })
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::ffi::OsStr;
    use std::fs::File;
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::*;
    use windows_sys::Win32::System::JobObjects::*;
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::*;

    fn wide(s: &OsStr) -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() }
    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE { unsafe { CloseHandle(self.0); } }
        }
    }
    impl Handle {
        fn into_file(self) -> File {
            let handle = self.0;
            std::mem::forget(self);
            unsafe { File::from_raw_handle(handle as _) }
        }
    }
    fn pipe(sa: &SECURITY_ATTRIBUTES) -> io::Result<(Handle, Handle)> {
        let mut read = Handle(std::ptr::null_mut());
        let mut write = Handle(std::ptr::null_mut());
        if unsafe { CreatePipe(&mut read.0, &mut write.0, sa, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { SetHandleInformation(read.0, HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((read, write))
    }

    struct Attributes { buffer: Vec<usize> }
    impl Attributes {
        fn new(handles: &mut [HANDLE]) -> io::Result<Self> {
            let mut bytes = 0;
            unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut bytes); }
            let mut attrs = Self { buffer: vec![0; bytes.div_ceil(std::mem::size_of::<usize>())] };
            if unsafe { InitializeProcThreadAttributeList(attrs.pointer(), 1, 0, &mut bytes) } == 0 {
                // An uninitialized list must not be passed to Delete.
                attrs.buffer.clear();
                return Err(io::Error::last_os_error());
            }
            if unsafe { UpdateProcThreadAttribute(attrs.pointer(), 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_mut_ptr() as _, std::mem::size_of_val(handles), std::ptr::null_mut(), std::ptr::null()) } == 0
            { return Err(io::Error::last_os_error()); }
            Ok(attrs)
        }
        fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST { self.buffer.as_mut_ptr() as _ }
    }
    impl Drop for Attributes {
        fn drop(&mut self) {
            if !self.buffer.is_empty() { unsafe { DeleteProcThreadAttributeList(self.pointer()); } }
        }
    }

    pub struct Process { process: Handle, job: Handle }
    impl Process {
        pub fn try_wait(&mut self) -> io::Result<Option<i32>> {
            match unsafe { WaitForSingleObject(self.process.0, 0) } {
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    if unsafe { GetExitCodeProcess(self.process.0, &mut code) } == 0 { return Err(io::Error::last_os_error()); }
                    Ok(Some(code as i32))
                }
                WAIT_TIMEOUT => Ok(None),
                _ => Err(io::Error::last_os_error()),
            }
        }
        pub fn wait(&mut self) -> io::Result<i32> {
            if unsafe { WaitForSingleObject(self.process.0, INFINITE) } != WAIT_OBJECT_0 { return Err(io::Error::last_os_error()); }
            self.try_wait()?.ok_or_else(|| io::Error::other("process did not exit"))
        }
        pub fn terminate(&mut self) { unsafe { TerminateJobObject(self.job.0, 1); } }
    }
    impl Drop for Process {
        fn drop(&mut self) { self.terminate(); let _ = self.wait(); }
    }

    pub fn spawn(command: &str, cwd: Option<&Path>) -> io::Result<CapturedProcess> {
        // Use the system shell, never a cmd.exe found in the workspace/PATH.
        let windows = std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("SystemRoot missing"))?;
        let shell = Path::new(&windows).join("System32").join("cmd.exe");
        let application = wide(shell.as_os_str());
        // lpApplicationName selects the absolute executable. Keep argv[0]
        // simple: cmd.exe's switch scanner can interpret a forward slash in
        // its own mixed-separator path as the /C switch.
        let mut cmdline = wide(OsStr::new(&format!("cmd.exe /D /S /C \"{command}\"")));
        let cwd = cwd.map(|p| wide(p.as_os_str()));
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: std::ptr::null_mut(), bInheritHandle: 1 };
        let (out_read, out_write) = pipe(&sa)?;
        let (err_read, err_write) = pipe(&sa)?;
        let nul = wide(OsStr::new("NUL"));
        let stdin = Handle(unsafe { CreateFileW(nul.as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE,
            &sa, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut()) });
        if stdin.0 == INVALID_HANDLE_VALUE { return Err(io::Error::last_os_error()); }
        let job = Handle(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
        if job.0.is_null() { return Err(io::Error::last_os_error()); }
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe { SetInformationJobObject(job.0, JobObjectExtendedLimitInformation,
            &limits as *const _ as _, std::mem::size_of_val(&limits) as u32) } == 0 { return Err(io::Error::last_os_error()); }
        let mut handles = [stdin.0, out_write.0, err_write.0];
        let mut attrs = Attributes::new(&mut handles)?;
        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = stdin.0;
        startup.StartupInfo.hStdOutput = out_write.0;
        startup.StartupInfo.hStdError = err_write.0;
        startup.lpAttributeList = attrs.pointer();
        let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { CreateProcessW(application.as_ptr(), cmdline.as_mut_ptr(), std::ptr::null(), std::ptr::null(),
            1, CREATE_SUSPENDED | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT, std::ptr::null(),
            cwd.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()), &startup.StartupInfo, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let process = Handle(info.hProcess);
        let thread = Handle(info.hThread);
        // Child has not run any code yet: descendants cannot escape assignment.
        if unsafe { AssignProcessToJobObject(job.0, process.0) } == 0 {
            let error = io::Error::last_os_error();
            unsafe { TerminateProcess(process.0, 1); WaitForSingleObject(process.0, INFINITE); }
            return Err(error);
        }
        let mut inner = Process { process, job };
        if unsafe { ResumeThread(thread.0) } == u32::MAX {
            let error = io::Error::last_os_error();
            inner.terminate();
            return Err(error);
        }
        drop(out_write);
        drop(err_write);
        Ok(CapturedProcess {
            stdout: Some(Box::new(out_read.into_file())),
            stderr: Some(Box::new(err_read.into_file())), inner,
        })
    }
}
