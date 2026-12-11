#!/usr/bin/env python3
"""Own a coordinator command and its ordinary subprocess descendants.

The supervisor is this file, launched with ``sys.executable -B``. Its inherited
anonymous status pipe is separate from the requested stdout/stderr; a retained
stdin pipe detects parent death. No socket or network capability is required.
On POSIX it remains an unreaped session/group anchor until close, including
after the requested command exits. On Windows it joins the parent's fresh
kill-on-close Job Object before creating the requested process, then closes its
temporary job handle. There is no taskkill/PID-tree fallback.

Use close() in a finally block or use the context manager. wait()/poll() report
the requested command; they do not imply that its descendants have exited.
close() is a synchronous, bounded cleanup barrier and raises if it cannot prove
the owned group/job has stopped. Cancellation may discard buffered child data;
caller-owned log streams are never closed or rewritten here.

This is lifecycle management for trusted coordinator commands, not a sandbox:
POSIX descendants must not deliberately detach with setsid/setpgid; Windows
commands must not delegate process creation to an unrelated external service.
Such out-of-band processes are outside this helper's ownership boundary.

Win32 declarations follow the official Microsoft Learn jobapi2.h/winnt.h docs:
https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/
https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_limit_information
https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_extended_limit_information
https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_accounting_information
https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-io_counters
"""
from __future__ import annotations

import ctypes
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import threading
import time
import uuid


STARTUP_TIMEOUT = 20.0
CLEANUP_TIMEOUT = 20.0
CANCELLED_EXIT_CODE = 125
PROTOCOL = "ALR-OWNED-PROCESS-92-1"
_SPAWN_LOCK = threading.Lock()


def _command(value):
    if isinstance(value, (str, bytes)):
        raise TypeError("OwnedProcess requires an argv sequence, not a shell command")
    command = [os.fspath(part) for part in value]
    if (not command or any(not isinstance(part, str) or "\0" in part for part in command)
            or not command[0]):
        raise ValueError("OwnedProcess requires a nonempty string argv without NUL bytes")
    return command


def _remaining(deadline):
    return max(0.0, deadline - time.monotonic())


class _WindowsApi:
    """Explicit Win32 ABI declarations; constructed only on Windows CPython."""

    def __init__(self):
        if os.name != "nt" or sys.implementation.name != "cpython":
            raise OSError("The Windows process owner requires Windows CPython")
        DWORD, BOOL, HANDLE = ctypes.c_uint32, ctypes.c_int32, ctypes.c_void_p
        LARGE_INTEGER, SIZE_T = ctypes.c_int64, ctypes.c_size_t

        class BasicLimit(ctypes.Structure):
            _fields_ = [("PerProcessUserTimeLimit", LARGE_INTEGER),
                        ("PerJobUserTimeLimit", LARGE_INTEGER), ("LimitFlags", DWORD),
                        ("MinimumWorkingSetSize", SIZE_T), ("MaximumWorkingSetSize", SIZE_T),
                        ("ActiveProcessLimit", DWORD), ("Affinity", SIZE_T),
                        ("PriorityClass", DWORD), ("SchedulingClass", DWORD)]

        class IoCounters(ctypes.Structure):
            _fields_ = [(name, ctypes.c_uint64) for name in
                        ("ReadOperationCount", "WriteOperationCount", "OtherOperationCount",
                         "ReadTransferCount", "WriteTransferCount", "OtherTransferCount")]

        class ExtendedLimit(ctypes.Structure):
            _fields_ = [("BasicLimitInformation", BasicLimit), ("IoInfo", IoCounters),
                        ("ProcessMemoryLimit", SIZE_T), ("JobMemoryLimit", SIZE_T),
                        ("PeakProcessMemoryUsed", SIZE_T), ("PeakJobMemoryUsed", SIZE_T)]

        class Accounting(ctypes.Structure):
            _fields_ = [("TotalUserTime", LARGE_INTEGER), ("TotalKernelTime", LARGE_INTEGER),
                        ("ThisPeriodTotalUserTime", LARGE_INTEGER),
                        ("ThisPeriodTotalKernelTime", LARGE_INTEGER),
                        ("TotalPageFaultCount", DWORD), ("TotalProcesses", DWORD),
                        ("ActiveProcesses", DWORD), ("TotalTerminatedProcesses", DWORD)]

        self.ExtendedLimit, self.Accounting = ExtendedLimit, Accounting
        self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        signatures = {
            "CreateJobObjectW": ([ctypes.c_void_p, ctypes.c_wchar_p], HANDLE),
            "OpenJobObjectW": ([DWORD, BOOL, ctypes.c_wchar_p], HANDLE),
            "SetInformationJobObject": ([HANDLE, ctypes.c_int32, ctypes.c_void_p, DWORD], BOOL),
            "QueryInformationJobObject":
                ([HANDLE, ctypes.c_int32, ctypes.c_void_p, DWORD, ctypes.POINTER(DWORD)], BOOL),
            "AssignProcessToJobObject": ([HANDLE, HANDLE], BOOL),
            "TerminateJobObject": ([HANDLE, DWORD], BOOL),
            "GetCurrentProcess": ([], HANDLE),
            "CloseHandle": ([HANDLE], BOOL),
        }
        for name, (arguments, result) in signatures.items():
            function = getattr(self.kernel, name)
            function.argtypes, function.restype = arguments, result
        # The fixed DWORD and pointer-sized fields above avoid LLP64 truncation.
        expected = 144 if ctypes.sizeof(HANDLE) == 8 else 112
        if ctypes.sizeof(ExtendedLimit) != expected or ctypes.sizeof(Accounting) != 48:
            raise OSError("Unsupported Win32 Job Object structure layout")

    @staticmethod
    def error(operation):
        error = ctypes.get_last_error()
        return OSError(error, f"{operation} failed: {ctypes.FormatError(error).strip()}")

    def check(self, value, operation):
        if not value:
            raise self.error(operation)
        return value

    def close(self, handle):
        self.check(self.kernel.CloseHandle(handle), "CloseHandle(job)")


class _WindowsJob:
    """Parent-only long-lived job ownership; no inheritable job handles."""

    def __init__(self, name):
        self.api = _WindowsApi()
        self.handle = None
        ctypes.set_last_error(0)
        handle = self.api.check(self.api.kernel.CreateJobObjectW(None, name), "CreateJobObjectW")
        if ctypes.get_last_error() == 183:  # ERROR_ALREADY_EXISTS: never adopt an existing job.
            self.api.close(handle)
            raise OSError("Refusing to adopt an existing named Job Object")
        try:
            limits = self.api.ExtendedLimit()
            limits.BasicLimitInformation.LimitFlags = 0x00002000  # KILL_ON_JOB_CLOSE, no breakaway.
            self.api.check(self.api.kernel.SetInformationJobObject(
                handle, 9, ctypes.byref(limits), ctypes.sizeof(limits)), "SetInformationJobObject")
        except BaseException:
            self.api.close(handle)
            raise
        self.handle = handle

    def terminate(self):
        if self.handle is not None:
            self.api.check(self.api.kernel.TerminateJobObject(
                self.handle, CANCELLED_EXIT_CODE), "TerminateJobObject")

    def active(self):
        info = self.api.Accounting()
        self.api.check(self.api.kernel.QueryInformationJobObject(
            self.handle, 1, ctypes.byref(info), ctypes.sizeof(info), None), "QueryInformationJobObject")
        return int(info.ActiveProcesses)

    def close_handle(self):
        if self.handle is not None:
            self.api.close(self.handle)
            self.handle = None


def _join_windows_job(name):
    """Open, assign this worker, and close before launching any user command.

    OpenJobObjectW cannot recreate a job that the parent already closed. An
    incompatible outer job therefore fails closed rather than spawning a child
    outside the requested ownership boundary.
    """
    api = _WindowsApi()
    handle = api.check(api.kernel.OpenJobObjectW(0x0001, False, name), "OpenJobObjectW")
    try:
        api.check(api.kernel.AssignProcessToJobObject(
            handle, api.kernel.GetCurrentProcess()), "AssignProcessToJobObject")
    finally:
        api.close(handle)


def _linux_group_active(group):
    """Count live owned group members; zombies cannot execute or write files.

    Only process state/group fields are read, never environments or command
    lines. The unreaped supervisor reserves this group ID during this check.
    """
    for entry in Path("/proc").iterdir():
        if not entry.name.isdecimal():
            continue
        try:
            raw = (entry / "stat").read_bytes()
        except (FileNotFoundError, ProcessLookupError):
            continue
        fields = raw[raw.rfind(b")") + 2:].split()
        if len(fields) < 4:
            raise RuntimeError("Could not verify a process state during owned group cleanup")
        if int(fields[2]) == group and fields[0] not in (b"Z", b"X"):
            return True
    return False


class OwnedProcess:
    """Run argv in an owned process group/job, with caller-owned output streams.

    pid is the supervisor PID. poll()/wait() return the command's exit code and
    retain ownership of remaining descendants. wait(timeout) raises the usual
    subprocess.TimeoutExpired without cancelling; close() performs cancellation.
    If cancellation precedes a command result, no command exit code is
    inferred from the supervisor's own exit status. Concurrent close()
    calls are serialized.

    stdout/stderr accept Popen file descriptors, open files, DEVNULL, or None;
    stderr may also be STDOUT. PIPE is rejected because this API has no output
    consumer and an undrained pipe could deadlock command completion.
    """

    def __init__(self, command, *, cwd, stdout, stderr):
        if os.name not in ("posix", "nt"):
            raise OSError(f"Unsupported process-ownership platform: {os.name}")
        if stdout == subprocess.PIPE or stderr == subprocess.PIPE:
            raise ValueError("OwnedProcess output streams cannot be undrained PIPEs")
        self.command = _command(command)
        self._condition = threading.Condition()
        self._close_lock = threading.Lock()
        self._process = self._status_stream = self._job = None
        self._status_read = self._status_write = None
        self._reader = None
        self._started = self._closing = self._closed = self._worker_reaped = False
        self._returncode = self._failure = None
        self._cleanup_failure = None
        token = uuid.uuid4().hex
        job_name = "Local\\ALR-R92-" + token if os.name == "nt" else None
        try:
            if os.name == "nt":
                self._job = _WindowsJob(job_name)
            self._status_read, self._status_write = os.pipe()
            launch = {"start_new_session": True, "pass_fds": (self._status_write,)}
            channel = {"fd": self._status_write}
            if os.name == "nt":
                import msvcrt
                status_handle = msvcrt.get_osfhandle(self._status_write)
                startup = subprocess.STARTUPINFO()
                startup.lpAttributeList = {"handle_list": [status_handle]}
                launch, channel = {"startupinfo": startup}, {"handle": status_handle}
            with _SPAWN_LOCK:
                # The explicit handle_list is the sole non-standard handle
                # inheritance on Windows. The job handle stays non-inheritable.
                if os.name == "nt":
                    os.set_handle_inheritable(status_handle, True)
                try:
                    self._process = subprocess.Popen(
                        [sys.executable, "-B", str(Path(__file__).resolve()), "--owned-worker"],
                        cwd=cwd, stdin=subprocess.PIPE, stdout=stdout, stderr=stderr,
                        close_fds=True, **launch)
                finally:
                    if os.name == "nt":
                        os.set_handle_inheritable(status_handle, False)
            os.close(self._status_write)
            self._status_write = None
            self._status_stream = os.fdopen(self._status_read, "rb", buffering=0)
            self._status_read = None
            self._reader = threading.Thread(target=self._read_control, name="alr92-owned-control", daemon=True)
            self._reader.start()
            request = {"schema": PROTOCOL, "channel": channel,
                       "job": job_name, "command": self.command}
            self._process.stdin.write(json.dumps(request, ensure_ascii=True).encode("ascii") + b"\n")
            self._process.stdin.flush()
            deadline = time.monotonic() + STARTUP_TIMEOUT
            with self._condition:
                while not self._started and self._failure is None:
                    remaining = _remaining(deadline)
                    if not remaining:
                        raise TimeoutError("Owned supervisor did not establish ownership before the startup deadline")
                    self._condition.wait(remaining)
                if self._failure is not None:
                    raise RuntimeError(self._failure)
        except BaseException as startup_error:
            try:
                self.close()
            except BaseException as cleanup_error:
                # Keep the failed operation as the primary exception. A
                # second failure while releasing partially acquired handles
                # remains visible as its explicit cause, not a replacement.
                raise startup_error from cleanup_error
            raise

    @property
    def pid(self):
        return self._process.pid

    def _read_control(self):
        try:
            while True:
                raw = self._status_stream.readline(65_537)
                if not raw:
                    raise EOFError("Owned supervisor status pipe closed")
                if len(raw) > 65_536 or not raw.endswith(b"\n"):
                    raise RuntimeError("Malformed owned-supervisor status frame")
                message = json.loads(raw)
                if not isinstance(message, dict):
                    raise RuntimeError("Owned-supervisor status frame must be an object")
                with self._condition:
                    if message.get("event") == "started":
                        if self._started or self._returncode is not None or self._failure is not None:
                            raise RuntimeError("Duplicate or late owned-supervisor start")
                        self._started = True
                    elif message.get("event") == "exited":
                        code = message["returncode"]
                        if (not self._started or type(code) is not int
                                or self._returncode is not None or self._failure is not None):
                            raise RuntimeError("Invalid owned-supervisor exit frame")
                        self._returncode = code
                    elif message.get("event") == "error":
                        if self._failure is not None or self._returncode is not None:
                            raise RuntimeError("Duplicate or late owned-supervisor error")
                        self._failure = "Owned supervisor: " + str(message["message"])
                    else:
                        raise RuntimeError("Unexpected owned-supervisor message")
                    self._condition.notify_all()
        except (EOFError, OSError, RuntimeError, ValueError, TypeError,
                KeyError, AttributeError) as error:
            with self._condition:
                # Closing the status pipe can legitimately produce EOF.
                # Invalid protocol frames, however, remain failures even if
                # close() has already started or an exit code was observed.
                if (self._failure is None
                        and (not isinstance(error, EOFError)
                             or (not self._closing and self._returncode is None))):
                    self._failure = "Owned supervisor ended before reporting the command result: " + type(error).__name__
                self._condition.notify_all()

    def poll(self):
        with self._condition:
            if self._cleanup_failure is not None:
                raise RuntimeError("Owned supervisor cleanup not verified") from self._cleanup_failure
            if self._failure is not None:
                raise RuntimeError(self._failure)
            if self._returncode is not None:
                return self._returncode
            if self._closed:
                raise RuntimeError("Owned supervisor closed without reporting a command result")
            return None

    def wait(self, timeout=None):
        if timeout is not None and timeout < 0:
            timeout = 0
        deadline = None if timeout is None else time.monotonic() + timeout
        with self._condition:
            while True:
                if self._cleanup_failure is not None:
                    raise RuntimeError("Owned supervisor cleanup not verified") from self._cleanup_failure
                # Inspect the protected state directly. Condition() uses an
                # RLock by default, so calling poll() here would be reentrant,
                # but would reacquire the lock unnecessarily.
                if self._failure is not None:
                    raise RuntimeError(self._failure)
                if self._returncode is not None:
                    return self._returncode
                if self._closed:
                    raise RuntimeError("Owned supervisor closed without reporting a command result")
                remaining = None if deadline is None else _remaining(deadline)
                if remaining == 0:
                    raise subprocess.TimeoutExpired(self.command, timeout)
                self._condition.wait(remaining)

    def _reap_worker(self, deadline):
        if self._process is None or self._worker_reaped:
            return
        try:
            self._process.wait(timeout=_remaining(deadline))
        except subprocess.TimeoutExpired as error:
            raise TimeoutError("Owned supervisor did not stop before the cleanup deadline") from error
        self._worker_reaped = True
        # CPython's Windows Handle.Close marks the handle closed, preventing a
        # second close in its finalizer. Release this process reference before
        # checking the Job Object's accounting barrier.
        if os.name == "nt":
            self._process._handle.Close()
        with self._condition:
            # The supervisor's process exit status is not the requested
            # command's exit status. Only an authenticated 'exited' control
            # frame may establish the command result; cleanup must not
            # invent a return code from the supervisor's cancellation.
            self._condition.notify_all()

    def _stop_posix(self, deadline):
        if self._process is None:
            return
        group = self._process.pid
        if not self._worker_reaped:
            # The supervisor is deliberately never reaped by poll()/wait().
            # Its PID therefore cannot be reused by an unrelated process group.
            try:
                os.killpg(group, signal.SIGKILL)
            except ProcessLookupError:
                # Popen returned only after start_new_session succeeded. An
                # absent group therefore has no remaining members to signal.
                pass
        if sys.platform.startswith("linux"):
            while _linux_group_active(group):
                if not _remaining(deadline):
                    raise TimeoutError("Owned POSIX group remains active after SIGKILL")
                time.sleep(min(0.02, _remaining(deadline)))
            self._reap_worker(deadline)
        else:
            self._reap_worker(deadline)
            while True:
                try:
                    os.killpg(group, 0)
                except ProcessLookupError:
                    break
                if not _remaining(deadline):
                    raise TimeoutError("Could not confirm that the owned POSIX group has exited")
                time.sleep(min(0.02, _remaining(deadline)))

    def _stop_windows(self, deadline):
        if self._job is not None:
            self._job.terminate()
        if self._process is not None and not self._worker_reaped:
            # Job termination normally stops the worker too. Give that exact
            # process handle a short grace period before using Popen.terminate
            # as a fallback for a worker that failed before joining the job.
            # Calling TerminateProcess immediately after TerminateJobObject
            # races with the worker's exit and can report access denied for an
            # already-terminated process.
            grace_deadline = min(deadline, time.monotonic() + 1.0)
            try:
                self._reap_worker(grace_deadline)
            except TimeoutError:
                try:
                    self._process.terminate()
                except OSError:
                    # The process may have exited between wait timeout and
                    # TerminateProcess. Accept only if the exact Popen handle
                    # now confirms exit; otherwise preserve the failure.
                    if self._process.poll() is None:
                        raise
                self._reap_worker(deadline)
        if self._job is not None:
            # Close the interval between the first termination and worker exit.
            self._job.terminate()
            while self._job.active():
                if not _remaining(deadline):
                    raise TimeoutError("Owned Windows Job Object still has active processes")
                time.sleep(min(0.02, _remaining(deadline)))
            self._job.close_handle()

    def close(self):
        """Stop owned descendants before returning; raise on unconfirmed cleanup.

        The operation is idempotent after success. A failed attempt retains the
        ownership state/handle so callers can retry; it never reports success
        while an owned process can still write. No unrelated PID is targeted.
        """
        with self._close_lock:
            if self._closed:
                return
            with self._condition:
                self._closing = True
            try:
                deadline = time.monotonic() + CLEANUP_TIMEOUT
                if os.name == "nt":
                    self._stop_windows(deadline)
                else:
                    self._stop_posix(deadline)
                if self._process is not None and self._process.stdin is not None:
                    self._process.stdin.close()
                for name in ("_status_write", "_status_read"):
                    descriptor = getattr(self, name)
                    if descriptor is not None:
                        os.close(descriptor)
                        setattr(self, name, None)
                if self._reader is not None:
                    self._reader.join(timeout=_remaining(deadline))
                    if self._reader.is_alive():
                        raise TimeoutError("Owned supervisor status pipe did not close")
                if self._status_stream is not None:
                    self._status_stream.close()
            except BaseException as error:
                with self._condition:
                    # A failed close retains ownership for a retry, but no
                    # observer may confuse it with a successful exit.
                    self._cleanup_failure = error
                    self._condition.notify_all()
                raise
            with self._condition:
                self._cleanup_failure = None
                self._closed = True
                self._condition.notify_all()

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc_value, traceback):
        self.close()


def _worker():
    status = None

    def report(message):
        status.write(json.dumps(message, ensure_ascii=True).encode("ascii") + b"\n")
        status.flush()

    try:
        request = json.loads(sys.stdin.buffer.readline(1_048_577))
        if request.get("schema") != PROTOCOL:
            raise ValueError("Unsupported owned-worker protocol")
        command = _command(request["command"])
        if os.name == "nt":
            import msvcrt
            handle = request["channel"]["handle"]
            os.set_handle_inheritable(handle, False)
            descriptor = msvcrt.open_osfhandle(handle, os.O_WRONLY | os.O_BINARY | os.O_NOINHERIT)
        elif os.name == "posix":
            descriptor = request["channel"]["fd"]
            os.set_inheritable(descriptor, False)
        else:
            raise OSError("Unsupported owned-worker platform")
        status = os.fdopen(descriptor, "wb", buffering=0)
        if os.name == "nt":
            _join_windows_job(request["job"])
        elif os.getsid(0) != os.getpid() or os.getpgrp() != os.getpid():
            raise RuntimeError("POSIX supervisor does not own its session and process group")

        def parent_watch():
            try:
                sys.stdin.buffer.read(1)
            except (EOFError, OSError):
                pass
            # Parent death also closes the only long-lived Windows job handle.
            # POSIX uses the retained group anchor to stop every ordinary child.
            if os.name == "posix":
                os.killpg(os.getpgrp(), signal.SIGKILL)
            os._exit(CANCELLED_EXIT_CODE)

        watcher = threading.Thread(target=parent_watch, name="alr92-parent-watch", daemon=True)
        watcher.start()
        process = subprocess.Popen(command, stdin=subprocess.DEVNULL, close_fds=True)
        report({"event": "started"})
        report({"event": "exited", "returncode": process.wait()})
        # Keep this session/group ID occupied after the requested leader exits.
        watcher.join()
        return CANCELLED_EXIT_CODE
    except BaseException as error:
        if status is not None:
            try:
                report({"event": "error", "message": f"{type(error).__name__}: {error}"})
            except (EOFError, OSError):
                pass
        else:
            print(f"Owned supervisor startup failed: {type(error).__name__}: {error}", file=sys.stderr)
        return CANCELLED_EXIT_CODE
    finally:
        if status is not None:
            status.close()


if __name__ == "__main__":
    if sys.argv[1:] != ["--owned-worker"]:
        raise SystemExit("This helper is launched by OwnedProcess, not as a standalone command")
    raise SystemExit(_worker())
