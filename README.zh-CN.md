# Koakuma — Every proof, with everything it needs.

Koakuma 是一个用于分享 Lean 4 证明的命令行工具。输入定理名，它会沿着导入关系收集所需的本地源码模块，生成独立的 Lake 项目。项目会记录 Git 提交和依赖版本，方便他人在原仓库之外重新编译、检验证明。

[English](README.md) · [入门指南（英文）](docs/getting-started.md) · [检查证明改动（英文）](docs/incremental.md) · [参与开发（英文）](CONTRIBUTING.md)

## 下载

[v1.0.2](https://github.com/YijieMiao/Koakuma/releases/tag/v1.0.2) · 2026 年 12 月 31 日

[下载预编译包](https://github.com/YijieMiao/Koakuma/releases/latest)，支持 macOS（Apple 芯片或 Intel）、Linux（x86-64 或 ARM64）和 Windows（x86-64）。按[安装说明](INSTALL.md)核对校验值，完整解压后运行 `./koakuma --version`。Windows PowerShell 中使用 `.\koakuma.exe --version`。无需安装 Rust 或 Cargo。

## 试着导出一条定理

[示例](examples/standalone/Doubling/Add.lean)证明两个自然数的和加倍，等于分别加倍后再相加。这个例子只用 Lean 核心库。

```lean
public theorem twice_add (m n : Nat) : twice (m + n) = twice m + twice n :=
  Nat.mul_add 2 m n
```

完整示例需要 Git、Bash、Python 3.11+ 和 elan。进入解压目录，在 Bash 中执行下面的命令。Windows 请使用 Git Bash 和原生 Windows 版 elan，确保能调用 `python`。macOS 和 Linux 使用 `python3`。

```bash
elan toolchain install leanprover/lean4:v4.36.0
export KOAKUMA="$PWD/koakuma"
if [[ -f "$KOAKUMA.exe" ]]; then KOAKUMA="$KOAKUMA.exe"; fi
bash tests/demo.sh --keep
```

如果希望从源码编译，请额外安装稳定版 Rust 和 Cargo。在 Linux 或 macOS 上，进入本仓库根目录运行

```bash
elan toolchain install leanprover/lean4:v4.36.0
cargo build --release --locked
export KOAKUMA="$PWD/target/release/koakuma"
bash tests/demo.sh --keep
```

脚本会导出 `Doubling.twice_add`，把原项目移到别处，再重新编译导出的项目。成功时，最后一行会显示

```text
Demo passed with 3 modules and 9 verification steps.
```

打开脚本打印的临时目录，进入 `snapshot/`。里面有[加倍的定义](examples/standalone/Doubling/Base.lean)、[这条定理](examples/standalone/Doubling/Add.lean)和[一个调用它两次的测试](examples/standalone/Doubling/Check.lean)。另一个文件里[关于零的引理](examples/standalone/Doubling/Zero.lean)没有被用到，所以不会导出。Koakuma 按完整文件提取，同一模块里的其他声明也会保留。

## 用在自己的项目里

在同一终端中保留 `KOAKUMA` 的设置，进入你信任的 Git 项目根目录。确认工作区干净，仓库已跟踪 `LICENSE`、`lean-toolchain` 和静态 `lakefile.toml`。先按项目原有方式编译库和准备保留的测试。下面的命令假设 `origin` 使用 HTTPS，并创建一个新的临时输出目录。

```bash
out=$(mktemp -d)
"$KOAKUMA" select --name MyResult --paper "My result" \
  --theorem MyLibrary.main_result --test MyLibrary.Examples \
  -o "$out/selection.toml" --export-to "$out/snapshot"
"$KOAKUMA" verify "$out/snapshot" --run
```

把定理名和测试模块名换成自己的。要一起导出多条定理，可以重复使用 `--theorem`。没有独立测试模块时，省略 `--test`。如果远程仓库用 SSH 连接，请用 `--url` 提供公开的 HTTPS 来源地址。首次编译时，下载锁定版本的 Git 依赖可能需要联网。

`verify --run` 会编译导出的项目，运行所选检查，并将公开接口和声明引用与原项目逐项比对。分项结果在导出目录的 `.lake/paper/verification.json` 中。单独运行 `verify` 只核对文件清单。分享前请检查文件、许可证和来源记录。构建和验证时会执行项目代码。

## 修改证明时

- 用 [`impact` 和 `check`](docs/incremental.md) 找出调用者，在已经验证的构建上试改一个证明。内核会回放改动所在的模块。分享新版本前仍需完整复验。
- 用 [`cone`](docs/cone.md) 区分定理陈述和证明各自依赖的声明。
- 用 [`select-batch`](docs/worker.md) 从同一项目批量导出多组结果，或用 [`prefetch`](docs/prefetch.md) 查看需要下载哪些 Mathlib 缓存。

## 设计与实现

Koakuma 由[苗祎杰](https://github.com/YijieMiao)设计，使用 GPT-6.3 Astra 完成代码实现。

[Apache 2.0 许可证](LICENSE) · [署名](NOTICE) · [设计思路（英文）](docs/design.md) · [版本记录（英文）](CHANGELOG.md)
