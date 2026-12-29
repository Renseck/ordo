# ConPTY of Windows 11, build 26300

What ConPTY drew for plain output, captured on 2026-12-29 by `crates/ordo-exec/tests/v54_conpty.rs` through ordo's own
pseudo-terminal (portable-pty 0.9.0, 32767 columns, 50 rows). Windows 11 26H2, build 26300.10248; `conhost.exe` and
`kernelbase.dll` are 10.0.26100.10248. No `conpty.dll` is found by name on that PC.

- `<case>.native.pty`: PowerShell 7 wrote the text, as raw bytes.
- `<case>.wsl.pty`: bash in the WSL distro Debian wrote it, through `wsl.exe`.
- `<case>.pipe`: the same script's bytes on a pipe. Both programs gave the same ones.

The text of every case is in that test. All of it is made up. Each case ran five times; the first form is here.

Sanitised before commit: the window title that ConPTY sets (`ESC ] 0 ; ... BEL`) had the program's path and now has `program`. Nothing
else changed, no movement either.
