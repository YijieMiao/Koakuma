# Run Koakuma without Rust

Download the [release](https://github.com/YijieMiao/Koakuma/releases/latest) for your machine and compare its SHA-256 digest with the matching line in `SHA256SUMS`. Extract the entire archive. The two command names run the same tool. You can copy just `koakuma` (or `koakuma.exe`) into a directory on your PATH.

| Platform | Archive label | Check the downloaded file |
| --- | --- | --- |
| Apple Silicon Mac | `macos-arm64` | `shasum -a 256 FILE` |
| Intel Mac | `macos-x86_64` | `shasum -a 256 FILE` |
| Linux on Intel or AMD | `linux-x86_64` | `sha256sum FILE` |
| Linux on ARM64 | `linux-arm64` | `sha256sum FILE` |
| Windows on Intel or AMD | `windows-x86_64` | `Get-FileHash FILE -Algorithm SHA256` in PowerShell |

Replace `FILE` with the archive path. The Linux builds use glibc. The binaries carry no publisher certificate or Apple notarization. Follow your system's security policy. You can also [build from source](https://github.com/YijieMiao/Koakuma#try-it-on-a-small-proof).

## Try the included example

From the extracted folder, run `./koakuma --version` or `.\koakuma.exe --version` in PowerShell. Help and version output work without Lean. For a complete export and rebuild, install Git, [elan](https://lean-lang.org/install/), Bash and Python 3.11 or later. Use `python3` on macOS and Linux. On Windows use **Git Bash** with native Windows elan and `python` on PATH. Keep Git line endings unchanged in exported snapshots. For WSL, use the Linux package and Linux dependencies.

In Bash, from the extracted folder, run

```bash
elan toolchain install leanprover/lean4:v4.36.0
bash tests/demo.sh --keep
```

Look for `Demo passed with 3 modules and 9 verification steps.` The example moves the original project aside before rebuilding. Use your project's pinned Lean version for your own work. Additional packages may require network access. Run builds only for trusted projects. See the [walkthrough](https://github.com/YijieMiao/Koakuma/blob/main/docs/getting-started.md) for details.

## 中文快速上手

从上表选择对应系统和芯片的压缩包，用表中命令核对 `SHA256SUMS` 中对应文件的校验值，解压后进入目录。无需安装 Rust 或 Cargo。运行 `./koakuma --version` 查看版本，Windows PowerShell 使用 `.\koakuma.exe --version`。

完整示例需要 Git、elan、Bash 和 Python 3.11 或以上。macOS 和 Linux 使用 `python3`，Windows 请在 Git Bash 中使用原生 Windows 版 elan 和 `python`。WSL 请选 Linux 包。在解压目录内执行上面的两条命令，成功后会看到 3 个模块和 9 个通过的验证步骤。请只运行可信项目的构建脚本。更多用法见[中文说明](https://github.com/YijieMiao/Koakuma/blob/main/README.zh-CN.md)。
