## Which file do I need?

| System | File | What it is |
| --- | --- | --- |
| Windows 10 or 11 | `…-windows-x64-setup.exe` | Installer. Adds the app to the Start menu. |
| Windows 10 or 11 | `…-windows-x64-portable.zip` | No install. Unzip and run `treesize-personal.exe`. |
| Ubuntu, Debian, Mint | `…-linux-amd64.deb` | Install with `sudo apt install ./<file>.deb`. |
| Any Linux | `…-linux-x86_64.AppImage` | No install. Run `chmod +x <file>.AppImage`, then start it. |
| Any Linux | `…-linux-x86_64.tar.gz` | The plain programs. Needs WebKitGTK 4.1 on the system. |

Both the zip and the tar.gz also hold `treescan`, the command line tool.

`SHA256SUMS.txt` lists a checksum for every file, to check a download with.

## Good to know

- The files are not code signed. On Windows, SmartScreen may say "Windows protected your PC" the first time. Choose **More info**, then **Run anyway**.
- On Windows the app uses the WebView2 runtime, which Windows 11 and current Windows 10 already have. The installer fetches it if it is missing.
- The Windows version is the main one and reads NTFS drives with a fast scanner of its own. The Linux version uses a simpler portable scanner, and deleted files go to the Trash.
