#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeFailure {
    Startup,
    UnknownCustody,
}
struct ChildBoundGroup {
    id: i32,
}
#[cfg(test)]
#[derive(Default)]
struct NativeOperationProbe {
    queries: std::cell::Cell<usize>,
    signals: std::cell::Cell<usize>,
    last_signal_target: std::cell::Cell<Option<i32>>,
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum NativeUnknownKind {
    Unclassified,
    MissingPipe,
    FlagsQuery,
    NonblockGuard,
    Read,
    Wait,
    Signal,
    RegisterGroup,
    RetireIncomplete,
}
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum NativeUnknownPhase {
    Unclassified,
    Configure,
    ReadMain,
    ReadConfigured,
    Wait,
    Signal,
    RegisterGroup,
    Retire,
}
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum NativeLane {
    None,
    Stdin,
    Stdout,
    Stderr,
}
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum NativeEndEvidence {
    Pending,
    NativeEof,
    ForcedClosedError,
}
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum NativeGroupClass {
    Present,
    Esrch,
    Error,
}
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct NativeUnknownRecord {
    pub(crate) kind: NativeUnknownKind,
    pub(crate) phase: NativeUnknownPhase,
    pub(crate) lane: NativeLane,
    pub(crate) stdout_eof: bool,
    pub(crate) stderr_eof: bool,
}
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct NativeCustodyDiagnostic {
    pub(crate) first_unknown: Option<NativeUnknownRecord>,
    pub(crate) stdout_end: NativeEndEvidence,
    pub(crate) stderr_end: NativeEndEvidence,
    pub(crate) last_registered_group: Option<NativeGroupClass>,
    pub(crate) retired: bool,
    pub(crate) has_child: bool,
    pub(crate) has_group: bool,
    pub(crate) terminal: bool,
    pub(crate) waited: bool,
}
#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct NativeSignalDiagnostic {
    pub(crate) signal: i32,
    pub(crate) registered_group: bool,
    pub(crate) target: i32,
    pub(crate) result: i32,
    pub(crate) errno: Option<i32>,
    pub(crate) terminal_before: bool,
    pub(crate) waited_before: bool,
}
enum NativeSignalTargetPolicy { OrderlyClose, DropInsurance }
pub fn guarded_pipe_read<F: FnOnce() -> std::io::Result<usize>>(
    observed_flags: Option<i32>,
    read: F,
) -> std::io::Result<usize> {
    if !observed_flags.is_some_and(|flags| flags & libc::O_NONBLOCK != 0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "FP005 C2 unknown or blocking owned pipe",
        ));
    }
    read()
}
// Private physical custody owner, shared by two test-only includes.
// This module consumes Commands; it cannot adopt a Child, PID or closure DTO.
use std::{io, os::fd::AsRawFd, process::{Child, Command}, time::{Duration, Instant}};
pub(crate) const READ_LIMIT: usize = 1024;
pub(crate) const CLOSE_LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug)]
pub(crate) struct ProcessObservation {
    pub(crate) terminal: bool,
    pub(crate) waited: bool,
    pub(crate) group_absent: Option<bool>,
    pub(crate) elapsed: Duration,
}
#[derive(Clone, Copy)]
pub(crate) enum ReadOrder { Main, Configured }
pub(crate) enum SpawnFailure { Spawn(io::Error), Custody }
pub(crate) struct NativeMainProcess {
    child: Option<Child>,
    registered_group: Option<ChildBoundGroup>,
    failure: Option<NativeFailure>,
    unknown_custody: bool,
    terminal: bool,
    waited: bool,
    exit_success: Option<bool>,
    stdout_eof: bool,
    stderr_eof: bool,
    close_deadline: Option<Instant>,
    retired: Option<ProcessObservation>,
    started: Option<Instant>,
    signal_diagnostics: Vec<NativeSignalDiagnostic>,
    first_unknown: Option<NativeUnknownRecord>,
    stdout_end: NativeEndEvidence,
    stderr_end: NativeEndEvidence,
    last_registered_group: std::cell::Cell<Option<NativeGroupClass>>,
    operation_probe: Option<std::rc::Rc<NativeOperationProbe>>,
    simulated_child_pid: Option<i32>,
    last_spawn_errno: Option<i32>,
    register_failure_once: bool,
}
impl NativeMainProcess {
    pub(crate) fn new() -> Self {
        Self { child:None, registered_group:None, failure:None,
            unknown_custody:false, terminal:false, waited:false, exit_success:None, stdout_eof:false,
            stderr_eof:false, close_deadline:None, retired:None, started:None,
            signal_diagnostics:Vec::new(), first_unknown:None,
            stdout_end:NativeEndEvidence::Pending, stderr_end:NativeEndEvidence::Pending,
            last_registered_group:std::cell::Cell::new(None), operation_probe:None,
            simulated_child_pid:None, last_spawn_errno:None, register_failure_once:false }
    }
    pub(crate) fn begin_attempt(&mut self) { self.started=Some(Instant::now()); }
    pub(crate) fn has_child(&self)->bool { self.child.is_some() }
    pub(crate) fn has_group(&self)->bool { self.registered_group.is_some() }
    pub(crate) fn terminal(&self)->bool { self.terminal }
    pub(crate) fn waited(&self)->bool { self.waited }
    pub(crate) fn exit_success(&self)->Option<bool> { self.exit_success }
    pub(crate) fn stdout_eof(&self)->bool { self.stdout_eof }
    pub(crate) fn stderr_eof(&self)->bool { self.stderr_eof }
    pub(crate) fn close_deadline(&self)->Option<Instant> { self.close_deadline }
    pub(crate) fn retired(&self)->Option<ProcessObservation> { self.retired }
    pub(crate) fn failure(&self)->Option<NativeFailure> { self.failure }
    pub(crate) fn unknown_custody(&self)->bool { self.unknown_custody }
    pub(crate) fn first_unknown(&self)->Option<NativeUnknownRecord> { self.first_unknown }
    pub(crate) fn stdout_end(&self)->NativeEndEvidence { self.stdout_end }
    pub(crate) fn stderr_end(&self)->NativeEndEvidence { self.stderr_end }
    pub(crate) fn signal_diagnostics(&self)->&[NativeSignalDiagnostic] { &self.signal_diagnostics }
    pub(crate) fn last_spawn_errno(&self)->Option<i32> { self.last_spawn_errno }
    pub(crate) fn native_closure(&self)->bool {
        !self.unknown_custody && self.first_unknown.is_none()
            && matches!(self.stdout_end,NativeEndEvidence::NativeEof)
            && matches!(self.stderr_end,NativeEndEvidence::NativeEof)
            && self.terminal && self.waited && self.retired.is_some()
    }
    pub(crate) fn diagnostic(&self)->NativeCustodyDiagnostic {
        NativeCustodyDiagnostic { first_unknown:self.first_unknown, stdout_end:self.stdout_end,
            stderr_end:self.stderr_end, last_registered_group:self.last_registered_group.get(),
            retired:self.retired.is_some(), has_child:self.child.is_some(),
            has_group:self.registered_group.is_some(), terminal:self.terminal, waited:self.waited }
    }
    pub(crate) fn spawn_and_retain(&mut self, command:&mut Command)->Result<(u32,i32),SpawnFailure> {
        if self.child.is_some() || self.retired.is_some() {return Err(SpawnFailure::Custody);}
        let child=command.spawn().map_err(|error| {
            self.last_spawn_errno=error.raw_os_error(); SpawnFailure::Spawn(error)
        })?;
        self.child=Some(child); // Custody BEFORE getpgid or any fallible pipe check.
        let pid=self.child.as_ref().unwrap().id();
        let group=unsafe { libc::getpgid(pid as i32) };
        let injected=std::mem::take(&mut self.register_failure_once);
        if injected {eprintln!("FP005_NATIVE_EARLY_CUSTODY PID={pid} PGID={group}");}
        if injected || group != pid as i32 || group <= 1 {
            self.note_unknown(NativeUnknownKind::RegisterGroup,NativeUnknownPhase::RegisterGroup,NativeLane::None);
            self.fail(NativeFailure::UnknownCustody);
            return Err(SpawnFailure::Custody);
        }
        self.registered_group=Some(ChildBoundGroup { id:group });
        Ok((pid,group))
    }
    pub(crate) fn configure_pipes(&mut self, stdin:bool)->Result<(),NativeFailure> {
        let child=self.child.as_ref().ok_or(NativeFailure::UnknownCustody)?;
        let mut reason=None;
        let mut lane=if stdin { NativeLane::Stdin } else { NativeLane::Stdout };
        let result=(if stdin {Self::configure_pipe(child.stdin.as_ref(),&mut reason)} else {Ok(())})
            .and_then(|_| {lane=NativeLane::Stdout; Self::configure_pipe(child.stdout.as_ref(),&mut reason)})
            .and_then(|_| {lane=NativeLane::Stderr; Self::configure_pipe(child.stderr.as_ref(),&mut reason)});
        if let Err(error)=result {
            self.note_unknown(reason.unwrap_or(NativeUnknownKind::Unclassified),NativeUnknownPhase::Configure,lane);
            self.fail(error);
        }
        result
    }
    // Immutable borrow carries data only; physical wait/signal remain here.
    pub(crate) fn with_live_child<T>(&self, body:impl FnOnce(&Child,i32)->T)->Option<T> {
        if self.unknown_custody || self.failure.is_some() || self.terminal || self.waited || self.retired.is_some() {return None;}
        let child=self.child.as_ref()?; let group=self.registered_group.as_ref()?.id;
        if unsafe {libc::getpgid(child.id() as i32)} != group {return None;}
        Some(body(child,group))
    }
    pub(crate) fn owned_binding(&self)->Option<(u32,i32)> {
        Some((self.child.as_ref()?.id(),self.registered_group.as_ref()?.id))
    }
    pub(crate) fn close_stdin(&mut self)->bool {
        self.child.as_mut().and_then(|child|child.stdin.take()).is_some()
    }
    pub(crate) fn write_stdin(&mut self, bytes:&[u8])->io::Result<usize> {
        let pipe=self.child.as_mut().and_then(|child|child.stdin.as_mut())
            .ok_or_else(||io::Error::new(io::ErrorKind::NotConnected,"missing held native stdin"))?;
        let flags=unsafe {libc::fcntl(pipe.as_raw_fd(),libc::F_GETFL)};
        if flags<0 || flags & libc::O_NONBLOCK == 0 {
            return Err(io::Error::new(io::ErrorKind::NotConnected,"unknown or blocking native stdin"));
        }
        io::Write::write(pipe,bytes)
    }
    pub(crate) fn block_stdout_for_test(&mut self)->Result<(),NativeFailure> {
        let fd=self.child.as_ref().and_then(|child|child.stdout.as_ref())
            .ok_or(NativeFailure::UnknownCustody)?.as_raw_fd();
        let flags=unsafe {libc::fcntl(fd,libc::F_GETFL)};
        if flags<0 || unsafe {libc::fcntl(fd,libc::F_SETFL,flags & !libc::O_NONBLOCK)}<0 {return Err(NativeFailure::UnknownCustody);}
        Ok(())
    }
    pub(crate) fn refuse_registration_once_for_test(&mut self) {
        assert!(self.child.is_none() && self.retired.is_none()); self.register_failure_once=true;
    }
    #[cfg(test)]
    pub(crate) fn note_unknown(
        &mut self,
        kind: NativeUnknownKind,
        phase: NativeUnknownPhase,
        lane: NativeLane,
    ) {
        if self.first_unknown.is_none() {
            self.first_unknown = Some(NativeUnknownRecord {
                kind,
                phase,
                lane,
                stdout_eof: self.stdout_eof,
                stderr_eof: self.stderr_eof,
            });
        }
    }
    pub(crate) fn fail(&mut self, failure: NativeFailure) {
        if matches!(failure, NativeFailure::UnknownCustody) {
            #[cfg(test)]
            self.note_unknown(
                NativeUnknownKind::Unclassified,
                NativeUnknownPhase::Unclassified,
                NativeLane::None,
            );
            self.unknown_custody = true;
        }
        if self.failure.is_none() {
            self.failure = Some(failure);
        }
    }
    fn configure_pipe<P: AsRawFd>(
        pipe: Option<&P>,
        reason: &mut Option<NativeUnknownKind>,
    ) -> Result<(), NativeFailure> {
        if pipe.is_none() {
            *reason = Some(NativeUnknownKind::MissingPipe);
        }
        let fd = pipe.ok_or(NativeFailure::UnknownCustody)?.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
        {
            *reason = Some(if flags < 0 {
                NativeUnknownKind::FlagsQuery
            } else {
                NativeUnknownKind::NonblockGuard
            });
            return Err(NativeFailure::UnknownCustody);
        }
        Ok(())
    }
    fn read_native_pipe<P: io::Read + AsRawFd>(
        pipe: Option<&mut P>,
        raw: &mut [u8; READ_LIMIT],
        reason: &mut Option<NativeUnknownKind>,
    ) -> io::Result<usize> {
        let missing = pipe.is_none();
        let flags = pipe.as_ref().and_then(|pipe| {
            let flags = unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_GETFL) };
            (flags >= 0).then_some(flags)
        });
        let result = guarded_pipe_read(flags, || match pipe {
            Some(pipe) => pipe.read(raw),
            None => Err(io::Error::new(
                io::ErrorKind::Other,
                "missing held native pipe",
            )),
        });
        if result.as_ref().err().is_some_and(|e| {
            !matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            )
        }) {
            *reason = Some(if missing {
                NativeUnknownKind::MissingPipe
            } else if flags.is_none() {
                NativeUnknownKind::FlagsQuery
            } else if flags.is_some_and(|f| f & libc::O_NONBLOCK == 0) {
                NativeUnknownKind::NonblockGuard
            } else {
                NativeUnknownKind::Read
            });
        }
        result
    }
    pub(crate) fn raw_group_absent(&self) -> Option<bool> {
        if let Some(retired) = self.retired {
            return retired.group_absent;
        }
        let group = self.registered_group.as_ref()?.id;
        #[cfg(test)]
        if let Some(probe) = &self.operation_probe {
            probe.queries.set(probe.queries.get() + 1);
            return Some(false); // Simulated identifier reuse, never a foreign syscall.
        }
        let result = match unsafe { libc::kill(-group, 0) } {
            0 => Some(false),
            -1 if io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) => Some(true),
            _ => None,
        };
        #[cfg(test)]
        self.last_registered_group.set(Some(match result {
            Some(false) => NativeGroupClass::Present,
            Some(true) => NativeGroupClass::Esrch,
            None => NativeGroupClass::Error,
        }));
        result
    }
    pub(crate) fn held_child_pid(&self) -> Option<i32> {
        if let Some(child) = &self.child {
            return Some(child.id() as i32);
        }
        #[cfg(test)]
        if self.operation_probe.is_some() {
            return self.simulated_child_pid;
        }
        None
    }
    pub(crate) fn signal(&mut self, signal: i32) {
        self.signal_with_policy(signal, NativeSignalTargetPolicy::OrderlyClose);
    }
    fn signal_with_policy(&mut self, signal: i32, policy: NativeSignalTargetPolicy) {
        if self.retired.is_some() {
            return;
        }
        let target = match policy {
            NativeSignalTargetPolicy::OrderlyClose if !self.waited => match self.held_child_pid() {
                Some(pid) => pid,
                None => return,
            },
            NativeSignalTargetPolicy::OrderlyClose | NativeSignalTargetPolicy::DropInsurance => match self.registered_group.as_ref() {
                Some(group) => -group.id,
                None if !self.waited => match self.held_child_pid() {
                    Some(pid) => pid,
                    None => return,
                },
                None => return,
            },
        };
        #[cfg(test)]
        if let Some(probe) = &self.operation_probe {
            probe.signals.set(probe.signals.get() + 1);
            probe.last_signal_target.set(Some(target));
            return;
        }
        let result = unsafe { libc::kill(target, signal) };
        let signal_errno = if result < 0 { io::Error::last_os_error().raw_os_error() } else { None };
        #[cfg(test)]
        if self.signal_diagnostics.len() < 4 {
            self.signal_diagnostics.push(NativeSignalDiagnostic {
                signal,
                registered_group: self.registered_group.is_some(),
                target,
                result,
                errno: signal_errno,
                terminal_before: self.terminal,
                waited_before: self.waited,
            });
        }
        if result < 0 && signal_errno != Some(libc::ESRCH) {
            #[cfg(test)]
            eprintln!("FP005_NATIVE_SIGNAL_NON_ESRCH signal={signal} registered_group={} target={target} result={result} errno={signal_errno:?} terminal_before={} waited_before={}", self.registered_group.is_some(), self.terminal, self.waited);
            #[cfg(test)]
            self.note_unknown(
                NativeUnknownKind::Signal,
                NativeUnknownPhase::Signal,
                NativeLane::None,
            );
            self.fail(NativeFailure::UnknownCustody);
        }
    }
    pub(crate) fn poll_wait(&mut self) {
        if self.waited {
            return;
        }
        match self.child.as_mut().map(|child| child.try_wait()) {
            Some(Ok(Some(status))) => {
                self.terminal = true;
                self.waited = true;
                self.exit_success = Some(status.success());
            }
            Some(Ok(None)) | None => {}
            Some(Err(_)) => {
                #[cfg(test)]
                self.note_unknown(
                    NativeUnknownKind::Wait,
                    NativeUnknownPhase::Wait,
                    NativeLane::None,
                );
                self.fail(NativeFailure::UnknownCustody);
            }
        }
    }

// The consumer receives bounded bytes only. Native EOF, forced-close and
// UNKNOWN are set by the same owner that executes fcntl/read.
pub(crate) fn drain<F>(&mut self,order:ReadOrder,consume:&mut F)
where F:FnMut(NativeLane,&[u8])->Result<(),NativeFailure> {
    if self.child.is_none() {return;}
    match order {
        ReadOrder::Main => {for stderr in [false,true] {for _ in 0..8 {
            if !self.read_once(stderr,NativeUnknownPhase::ReadMain,consume) {break;}
        }}},
        ReadOrder::Configured => {for _ in 0..8 {for stderr in [false,true] {
            self.read_once(stderr,NativeUnknownPhase::ReadConfigured,consume);
        }}},
    }
}
fn read_once<F>(&mut self,stderr:bool,phase:NativeUnknownPhase,consume:&mut F)->bool
where F:FnMut(NativeLane,&[u8])->Result<(),NativeFailure> {
    if self.close_deadline.is_some_and(|d|Instant::now()>=d)
        || if stderr {self.stderr_eof} else {self.stdout_eof} {return false;}
    let lane=if stderr {NativeLane::Stderr} else {NativeLane::Stdout};
    let mut raw=[0u8;READ_LIMIT];
    let child=self.child.as_mut().unwrap();
    let mut reason=None;
    let read=if stderr {Self::read_native_pipe(child.stderr.as_mut(),&mut raw,&mut reason)}
        else {Self::read_native_pipe(child.stdout.as_mut(),&mut raw,&mut reason)};
    match read {
        Ok(0)=>{
            if stderr {self.stderr_eof=true;self.stderr_end=NativeEndEvidence::NativeEof;}
            else {self.stdout_eof=true;self.stdout_end=NativeEndEvidence::NativeEof;}
            false
        },
        Ok(n)=>{if let Err(error)=consume(lane,&raw[..n]) {self.fail(error);} true},
        Err(e) if e.kind()==io::ErrorKind::WouldBlock=>false,
        Err(e) if e.kind()==io::ErrorKind::Interrupted=>true,
        Err(_)=>{
            self.note_unknown(reason.unwrap_or(NativeUnknownKind::Unclassified),phase,lane);
            self.fail(NativeFailure::UnknownCustody);
            if stderr {self.stderr_end=NativeEndEvidence::ForcedClosedError;
                self.child.as_mut().unwrap().stderr.take();self.stderr_eof=true;}
            else {self.stdout_end=NativeEndEvidence::ForcedClosedError;
                self.child.as_mut().unwrap().stdout.take();self.stdout_eof=true;}
            false
        },
    }
}
fn snapshot_with_raw(&self,raw:Option<bool>)->ProcessObservation {
    let group_absent=if self.unknown_custody || (raw==Some(true) && !(self.stdout_eof && self.stderr_eof)) {None} else {raw};
    ProcessObservation {terminal:self.terminal,waited:self.waited,group_absent,
        elapsed:self.started.map(|start|start.elapsed()).unwrap_or(Duration::ZERO)}
}
pub(crate) fn snapshot(&self)->ProcessObservation {
    self.retired.unwrap_or_else(||self.snapshot_with_raw(self.raw_group_absent()))
}
pub(crate) fn retire_known_group<F>(&mut self,order:ReadOrder,consume:&mut F)
where F:FnMut(NativeLane,&[u8])->Result<(),NativeFailure> {
    if self.retired.is_some() || !self.terminal || !self.waited || self.child.is_none()
        || self.raw_group_absent()!=Some(true) {return;}
    self.drain(order,consume);
    if !(self.stdout_eof && self.stderr_eof) {
        self.note_unknown(NativeUnknownKind::RetireIncomplete,NativeUnknownPhase::Retire,NativeLane::None);
        self.fail(NativeFailure::UnknownCustody);
    }
    let observation=self.snapshot_with_raw(Some(true));
    self.child.take();self.registered_group.take();self.retired=Some(observation);
}
    pub(crate) fn close<F>(&mut self, allowance: Duration, order:ReadOrder, consume:&mut F) -> ProcessObservation
    where F:FnMut(NativeLane,&[u8])->Result<(),NativeFailure> {
        if self.child.is_none() {
            return self.snapshot();
        }
        let first = self.close_deadline.is_none();
        let deadline = *self
            .close_deadline
            .get_or_insert_with(|| Instant::now() + allowance.min(CLOSE_LIMIT));
        self.drain(order,consume);
        self.poll_wait();
        self.retire_known_group(order,consume);
        if self.retired.is_some() {
            return self.snapshot();
        }
        if first && Instant::now() < deadline {
            self.signal(libc::SIGTERM);
        }
        let kill_at = Instant::now() + Duration::from_millis(100);
        let mut direct_killed = !first;
        let mut group_killed = !first;
        while Instant::now() < deadline {
            self.drain(order,consume);
            if Instant::now() >= deadline {
                break;
            }
            self.poll_wait();
            self.retire_known_group(order,consume);
            if self.retired.is_some() {
                break;
            }
            let o = self.snapshot();
            if o.terminal
                && o.waited
                && self.raw_group_absent() == Some(true)
                && self.stdout_eof
                && self.stderr_eof
            {
                break;
            }
            if Instant::now() >= kill_at {
                if !self.waited && !direct_killed {
                    self.signal(libc::SIGKILL);
                    direct_killed = true;
                } else if self.waited && !group_killed {
                    self.signal(libc::SIGKILL);
                    group_killed = true;
                }
            }
            std::thread::sleep(
                Duration::from_millis(2)
                    .min(deadline.saturating_duration_since(Instant::now())),
            );
        }
        self.snapshot()
    }
    #[cfg(test)]
    pub fn simulated_retired_reuse_for_test(mut self) -> (usize, usize) {
        assert!(self.child.is_none() && self.registered_group.is_none());
        let retired = self
            .retired
            .take()
            .expect("actual native retirement precedes reuse simulation");
        let probe = std::rc::Rc::new(NativeOperationProbe::default());
        self.operation_probe = Some(probe.clone());
        self.registered_group = Some(ChildBoundGroup { id: 2 });
        self.simulated_child_pid = Some(2);
        // Calibrate the same owner sites against virtual reused identity;
        // the interception prevents any syscall against this model ID.
        assert_eq!(self.raw_group_absent(), Some(false));
        self.signal(libc::SIGTERM);
        assert_eq!((probe.queries.get(), probe.signals.get()), (1, 1));
        self.retired = Some(retired);
        probe.queries.set(0);
        probe.signals.set(0);
        self.raw_group_absent();
        self.snapshot();
        self.close(CLOSE_LIMIT,ReadOrder::Main,&mut |_,_|Ok(()));
        self.signal(libc::SIGKILL);
        drop(self);
        (probe.queries.get(), probe.signals.get())
    }
    #[cfg(test)]
    pub(crate) fn simulated_bound_drop_insurance_for_test(mut self) -> (usize, usize, Option<i32>) {
        assert!(self.child.is_none() && self.registered_group.is_none() && self.retired.is_none());
        let probe = std::rc::Rc::new(NativeOperationProbe::default());
        self.operation_probe = Some(probe.clone());
        self.simulated_child_pid = Some(2);
        self.registered_group = Some(ChildBoundGroup { id: 2 });
        self.terminal = false;
        self.waited = false;
        drop(self);
        (probe.queries.get(), probe.signals.get(), probe.last_signal_target.get())
    }
    #[cfg(test)]
    pub fn simulated_unbound_waited_for_test(mut self) -> (usize, usize) {
        assert!(self.child.is_none() && self.registered_group.is_none());
        let probe = std::rc::Rc::new(NativeOperationProbe::default());
        self.operation_probe = Some(probe.clone());
        self.simulated_child_pid = Some(2); // Virtual held-child ID, never sent to libc.
                                            // The same production signal eligibility branch admits an unbound
                                            // held ID only before wait. Calibrate that contrast, then measure.
        self.waited = false;
        self.signal(libc::SIGTERM);
        assert_eq!(probe.signals.get(), 1);
        probe.signals.set(0);
        self.terminal = true;
        self.waited = true;
        self.snapshot();
        self.close(CLOSE_LIMIT,ReadOrder::Main,&mut |_,_|Ok(()));
        self.signal(libc::SIGKILL);
        drop(self);
        (probe.queries.get(), probe.signals.get())
    }

}
impl Drop for NativeMainProcess {
    fn drop(&mut self) {
        // Signal insurance only: no new wait, deadline, or success receipt.
        if self.retired.is_none()
            && self.held_child_pid().is_some()
            && !(self.terminal && self.waited && self.raw_group_absent() == Some(true))
        {
            self.signal_with_policy(libc::SIGKILL, NativeSignalTargetPolicy::DropInsurance);
        }
    }
}

#[cfg(test)]
mod source_controls {
    use super::*;
    #[test]
    fn shared_core_available_without_business_imports() {
        let core=NativeMainProcess::new();
        assert_eq!(READ_LIMIT,1024);assert_eq!(CLOSE_LIMIT,Duration::from_secs(2));
        assert!(!core.has_child());assert!(!core.has_group());assert!(!core.native_closure());
        assert_eq!(core.exit_success(),None);
    }
}
