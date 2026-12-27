<#
The process -Id and its console host, per thread: state, wait reason, the system call that it waits in, and its CPU
time, twice, one second apart; and of the process -Test the one thread named -Reader, which reads the console's output. For a console test that failed (stall.rs).

Windows itself says which console host serves a process (ProcessConsoleHostProcess, the class 49 of
NtQueryInformationProcess), so nothing is guessed from parents or command lines. The numbers of the system calls come
from this machine's own ntdll.
A thread that has a name is shown with it.
-HostOnly prints only the id of the console host.

On stderr it tells how far it came, so that a wait in vain for it tells a slow start of pwsh, without either line, from
a slow compile, with only the first.
#>
param([Parameter(Mandatory)][int]$Id, [int]$Test, [string]$Reader, [switch]$HostOnly)
$ErrorActionPreference = 'Stop'
[Console]::Error.WriteLine('threads.ps1: begins')
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Nt {
    [DllImport("ntdll.dll")]
    static extern int NtQueryInformationProcess(IntPtr process, int what, out IntPtr value, int size, IntPtr returned);
    [DllImport("ntdll.dll")]
    static extern int NtQueryInformationThread(IntPtr thread, int what, IntPtr[] value, int size, IntPtr returned);
    [DllImport("kernel32.dll")]
    static extern IntPtr OpenThread(int access, bool inherit, int id);
    [DllImport("kernel32.dll")]
    static extern int GetThreadDescription(IntPtr thread, out IntPtr name);
    [DllImport("kernel32.dll")]
    static extern IntPtr LocalFree(IntPtr memory);
    [DllImport("kernel32.dll")]
    static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr GetModuleHandle(string name);
    [DllImport("kernel32.dll", CharSet = CharSet.Ansi)]
    static extern IntPtr GetProcAddress(IntPtr module, string name);

    // The low two bits are flags.
    public static long ConsoleHost(IntPtr process) {
        IntPtr value;
        int status = NtQueryInformationProcess(process, 49, out value, IntPtr.Size, IntPtr.Zero);
        return status == 0 ? (long)value & ~3L : 0;
    }

    // mov r10, rcx; mov eax, <number>: how each of these begins on x64. -1 when it does not.
    public static int NumberOf(string call) {
        IntPtr at = GetProcAddress(GetModuleHandle("ntdll.dll"), call);
        if (at == IntPtr.Zero || Marshal.ReadInt32(at) != unchecked((int)0xB8D18B4C)) return -1;
        return Marshal.ReadInt32(at, 4);
    }

    public static string NameOf(int id) {
        IntPtr thread = OpenThread(0x0800, false, id), name;
        if (thread == IntPtr.Zero) return "";
        string text = GetThreadDescription(thread, out name) >= 0 ? Marshal.PtrToStringUni(name) : "";
        CloseHandle(thread);
        LocalFree(name);
        return text;
    }

    // ThreadLastSystemCall (21): the first argument, then the number. Only a thread that waits has one.
    public static int LastCall(int id, out long argument) {
        argument = 0;
        IntPtr thread = OpenThread(0x0048, false, id);
        if (thread == IntPtr.Zero) return -1;
        IntPtr[] value = new IntPtr[2];
        int status = NtQueryInformationThread(thread, 21, value, 2 * IntPtr.Size, IntPtr.Zero);
        CloseHandle(thread);
        if (status != 0) return -1;
        argument = (long)value[0];
        return (int)((long)value[1] & 0xFFFF);
    }
}
'@
[Console]::Error.WriteLine('threads.ps1: compiled')

$console = Get-Process -Id $Id
$hostId = [Nt]::ConsoleHost($console.Handle)
if ($HostOnly) { $hostId; exit 0 }

$calls = @{}
foreach ($name in 'NtCreateFile', 'NtOpenFile', 'NtReadFile', 'NtWriteFile', 'NtDeviceIoControlFile', 'NtFsControlFile', 'NtWaitForSingleObject',
    'NtWaitForMultipleObjects', 'NtDelayExecution', 'NtWaitForAlertByThreadId', 'NtWaitForWorkViaWorkerFactory',
    'NtRemoveIoCompletion', 'NtRemoveIoCompletionEx', 'NtFlushBuffersFile', 'NtClose', 'NtWaitForKeyedEvent',
    'NtSuspendThread', 'NtSuspendProcess', 'NtAlpcSendWaitReceivePort') {
    $number = [Nt]::NumberOf($name)
    if ($number -ge 0) { $calls[$number] = $name }
}

function Get-Threads([Diagnostics.Process]$Process, [string]$Only) {
    $Process.Refresh()
    foreach ($t in $Process.Threads) {
        $name = [Nt]::NameOf($t.Id)
        if ($Only -and $name -ne $Only) { continue }
        $argument = 0L
        $call = [Nt]::LastCall($t.Id, [ref]$argument)
        $waits = $t.ThreadState -eq 'Wait'
        $named = $call -lt 0 ? '-' : $calls.ContainsKey($call) ? $calls[$call] : "call 0x$('{0:x}' -f $call)"
        [pscustomobject]@{
            Id = $t.Id; Name = $name ? " ($name)" : ''
            State = $waits ? "Wait $($t.WaitReason)" : "$($t.ThreadState)"
            Call = $waits -and $call -ge 0 ? "$named(0x$('{0:x}' -f $argument))" : '-'
            Cpu = try { $t.TotalProcessorTime.TotalMilliseconds } catch { -1 }
        }
    }
}

$both = @([pscustomobject]@{ What = 'the console'; Only = ''; Process = $console })
if ($hostId) { $both += [pscustomobject]@{ What = 'its console host'; Only = ''; Process = Get-Process -Id $hostId -ErrorAction Ignore } }
else { 'its console host: Windows names none' }
if ($Test) { $both += [pscustomobject]@{ What = 'its reader in the test program'; Only = $Reader; Process = Get-Process -Id $Test } }
$both = @($both | Where-Object Process)
$first = [Collections.Generic.List[object]]::new()
foreach ($b in $both) { $first.Add(@(Get-Threads $b.Process $b.Only)) }
Start-Sleep -Seconds 1
for ($n = 0; $n -lt $both.Count; $n++) {
    $p = $both[$n].Process
    "$($both[$n].What): process $($p.Id), $($p.Path), $($p.HandleCount) handles"
    $then = @{}
    foreach ($t in $first[$n]) { $then[$t.Id] = $t }
    $now = @(Get-Threads $p $both[$n].Only)
    if (-not $now) { '  THERE IS NO SUCH THREAD' }
    foreach ($t in $now) {
        $was = $then[$t.Id]
        $before = $was ? "$($was.State) $($was.Call) $($was.Cpu) ms" : 'not there yet'
        "  thread $($t.Id)$($t.Name): $before; 1 s later: $($t.State) $($t.Call) $($t.Cpu) ms"
    }
}
