<#
Temporary, never for main. Attaches to the console of process -Id and tells what waits in its input buffer:
  a. the number of waiting records, and the records (peeked, not taken)
  b. whether CONIN$ is signalled: WaitForSingleObject with timeout 0
  c. the input mode
  d. a and b again after one added key record (F24), and whether ordo woke
-Log is where that ordo logs every input event that it receives.
#>
param([Parameter(Mandatory)][int]$Id, [string]$Log)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
public static class Con {
    [StructLayout(LayoutKind.Explicit, Size = 20)]
    public struct Record {
        [FieldOffset(0)] public ushort Type;
        [FieldOffset(4)] public int Down;
        [FieldOffset(8)] public ushort Repeat;
        [FieldOffset(10)] public ushort Key;
        [FieldOffset(12)] public ushort Scan;
        [FieldOffset(14)] public ushort Char;
        [FieldOffset(16)] public uint State;
    }
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool FreeConsole();
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool AttachConsole(int id);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr CreateFileW(string name, uint access, uint share, IntPtr security, uint how, uint flags, IntPtr like);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool GetNumberOfConsoleInputEvents(IntPtr h, out uint n);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool PeekConsoleInputW(IntPtr h, [Out] Record[] r, uint n, out uint got);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool WriteConsoleInputW(IntPtr h, Record[] r, uint n, out uint put);
    [DllImport("kernel32.dll", SetLastError = true)] static extern uint WaitForSingleObject(IntPtr h, uint ms);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool GetConsoleMode(IntPtr h, out uint mode);
    static IntPtr input;
    static void Must(bool ok, string what) { if (!ok) throw new Win32Exception(Marshal.GetLastWin32Error(), what); }

    public static void Attach(int id) {
        FreeConsole();
        Must(AttachConsole(id), "AttachConsole");
        input = CreateFileW("CONIN$", 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
        Must(input != new IntPtr(-1), "CONIN$");
    }
    public static void Leave() { FreeConsole(); }
    public static uint Count() { uint n; Must(GetNumberOfConsoleInputEvents(input, out n), "count"); return n; }
    public static string Look() {
        // The signal first: nothing here can change it before it was read.
        uint wait = WaitForSingleObject(input, 0);
        uint n = Count(), got;
        string signal = wait == 0 ? "SIGNALLED" : wait == 258 ? "NOT SIGNALLED" : "wait failed: " + wait;
        StringBuilder text = new StringBuilder("waiting records: " + n + "; CONIN$ " + signal);
        if (n == 0) return text.ToString();
        Record[] r = new Record[Math.Min(n, 400)];
        Must(PeekConsoleInputW(input, r, (uint)r.Length, out got), "peek");
        for (int i = 0; i < got; i++) {
            text.Append("\n    ");
            if (r[i].Type == 1) text.AppendFormat("key {0} vk 0x{1:x2} char 0x{2:x4} state 0x{3:x} repeat {4}", r[i].Down != 0 ? "down" : "up  ", r[i].Key, r[i].Char, r[i].State, r[i].Repeat);
            else text.Append("type 0x" + r[i].Type.ToString("x"));
        }
        return text.ToString();
    }
    public static string Mode() { uint m; Must(GetConsoleMode(input, out m), "mode"); return "0x" + m.ToString("x"); }
    public static void Add() {
        uint put;
        Must(WriteConsoleInputW(input, new[] { new Record { Type = 1, Down = 1, Repeat = 1, Key = 0x87 } }, 1, out put), "write");
    }
}
'@
function Get-Now { [DateTime]::UtcNow.ToString('HH:mm:ss.fff') }
function Get-Told { if ($Log -and (Test-Path $Log)) { @(Get-Content $Log) } else { @() } }
function Write-Told([string]$Text) { [Console]::Out.WriteLine($Text); [Console]::Out.Flush() }
[Con]::Attach($Id)
try {
    Write-Told "$(Get-Now) a, b: $([Con]::Look())"
    Write-Told "$(Get-Now) c: input mode $([Con]::Mode())"
    Start-Sleep -Seconds 1
    Write-Told "$(Get-Now) a, b, 1 s later: $([Con]::Look())"
    $told = Get-Told
    Write-Told "$(Get-Now) ordo logged $($told.Count) input events, the last of them:"
    $told | Select-Object -Last 40 | ForEach-Object { Write-Told "    $_" }
    $before = [Con]::Count()
    $cpu = (Get-Process -Id $Id).TotalProcessorTime.TotalMilliseconds
    [Con]::Add()
    Write-Told "$(Get-Now) d: one key record (F24) added to $before; at once: $([Con]::Look())"
    Start-Sleep -Seconds 2
    Write-Told "$(Get-Now) d, 2 s later: $([Con]::Look())"
    $new = @(Get-Told | Select-Object -Skip $told.Count)
    $cpu = (Get-Process -Id $Id).TotalProcessorTime.TotalMilliseconds - $cpu
    Write-Told "$(Get-Now) d: ordo $($new.Count ? 'WOKE' : 'DID NOT WAKE'): $($new.Count) new input events; $cpu ms of CPU"
    $new | ForEach-Object { Write-Told "    $_" }
}
finally { [Con]::Leave() }
