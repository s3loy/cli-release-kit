# 用 relship 给 Rust 命令行工具打包

你决定发哪些程序和文件，`relship` 负责按指定的 Git 提交构建、解包、运行检查，再核对归档和校验值。每个 Cargo 包在每个目标平台上生成一份归档。发布到哪里、何时上传，由你决定。

## 安装一次

准备 Git 和 Rust 1.96.0，在 **relship 源码目录**执行以下命令。

```sh
cargo install --locked --path .
relship --version
```

这会安装两个命令。`relship` 用于本机构建和核验 Rust CLI。`relship-lab` 提供实验功能，包括查看包内文件、对照 GitHub Release 和查询 Repology。0.1.0 目前是本地候选版本，[支持范围](support.md#support-matrix)按实际测试过的系统和架构划分。

## 在自己的项目里选包

切换到 **要打包的 CLI 项目**，在同一个终端里操作。Git 根目录应当也是 Cargo 工作区根目录。先确认有 `Cargo.lock`，且 Git 忽略 `target/`。

```sh
relship init --print
relship init
```

第一条命令只预览，第二条创建 `release.toml`，已有文件不会被覆盖。如果工作区里有多个程序，可以给两条命令都加上 `--package 包名`，重复使用就能选多个 Cargo 包。要从一个包里挑出部分程序，编辑 `binaries`。

也可以直接手写。下面这份精简配置适用于根目录的 `xh` 包，目标是 GNU Linux ARM64。换成自己的项目时，保留 `init --print` 里的包名、二进制名、目标和工作区成员的 `manifest` 路径。把示例文件换成已提交的真实资源，没有附带文件就写 `assets = []`。修改已有配置时直接替换对应字段，避免重复写同一个键。

```toml
schema = 1
targets = ["aarch64-unknown-linux-gnu"]

[[products]]
package = "xh"
binaries = ["xh"]
assets = [
  { source = "LICENSE", path = "LICENSE" },
  { source = "doc/xh.1", path = "xh.1" },
]
```

- 主程序放在 `binaries` 第一位。初始化时优先选择 Cargo 的 `default-run`，并提示程序依赖的功能开关。默认会检查每个程序的 `--version` 标准输出，版本号需要是独立的一段文本，例如 `xh 0.26.2`。
- `assets` 左边是源码里的相对路径，右边是解压后的路径。额外的 `checks` 通过 `KIT_BINARY` 运行解压出来的主程序，通过 `KIT_ARCHIVE_DIR` 检查其他文件。
- [xh 完整配置](../examples/consumers/xh/release.toml) 包含补全脚本和 HTTP、HTTPS 测试。[git-cliff 配置](../examples/consumers/git-cliff/release.toml) 展示如何先生成手册和补全脚本，再把它们与三个程序一起打包。

**审阅并提交配置、锁文件、脚本和静态资源。** 规划时要求工作区干净。`target/` 之外被忽略的文件也会阻止规划。脚本会以你的权限运行，执行前要确认其内容。

## 每次发布前先看计划

下面的示例使用 sh、bash 或 zsh。每次规划都会创建一个新目录，方便保留上次的结果。

```sh
relship doctor &&
  mkdir -p target/release-kit &&
  run=$(mktemp -d target/release-kit/run.XXXXXX) &&
  relship plan --human --output "$run/plan.json"
```

先看提交、包名、版本、架构和归档里有哪些文件。尤其要留意 `Clean before each target`，每个目标开始构建前都会删除配置里列出的 `generated` 目录。计划和成品要放在这些目录之外。只想预览时可以用 `relship plan --human`。

## 构建并核对成品

```sh
relship rehearse --human --plan "$run/plan.json" --output "$run/attempt-1" &&
  relship verify --output "$run/attempt-1"
```

验过的文件在 **`$run/attempt-1/verified/`**。Linux 和 macOS 生成 `.tar.gz`，Windows 生成 `.zip`。把对应归档和 `SHA256SUMS` 交给自己的发布流程。保留对应提交的干净检出目录、计划、执行记录和 `verified/`，以后可以离线复核。升级 relship 后，重新生成并审阅计划再构建。

| 遇到的情况 | 操作 |
| --- | --- |
| `doctor` 提示外部 Cargo 配置 | 检查上级目录的 `.cargo/config.toml`、`.cargo/config` 和 `CARGO_HOME`。在干净的 Cargo 环境中重试，项目依赖的配置应放回仓库审阅并提交。 |
| 想看上一次运行结果和日志位置 | `relship status --output "$run/attempt-1"` 只读记录。文件有没有被改过要用 `verify` 检查。 |
| 没改源码，想重试 | 复用计划，把 `--output` 换成 `"$run/attempt-2"`。改过输入就重新提交、规划。 |
| 只生成了 `build-only/` | 运行时检查被跳过。换到与目标匹配的主机，在新目录里去掉 `--skip-runtime` 重跑。 |
| 要在脚本里读结果 | `plan --json` 把计划写到标准输出，保存计划用 `plan --output 文件名`。即使构建失败，`status --json` 读到记录也会成功退出。要确认成品可用，请检查 `verify` 的退出码。 |

## 查看实际发出了什么

```sh
relship-lab distribution report --attempt "$run/attempt-1" \
  --format html --output "$run/packages.html"
```

在浏览器打开 `$run/packages.html`，按架构和格式筛选。点包名能查到文件列表、权限和 SHA-256。默认只在本地核验。要同时查看公开记录，给命令加上下列参数，并给输出文件换个新名字。

| 要确认的事 | 参数 |
| --- | --- |
| GitHub 的某次正式发布里有没有同一份文件 | `--github OWNER/REPO --tag TAG`，核对文件名、上传状态、大小和摘要 |
| 发行版仓库里提供的是哪个版本 | `--repology PROJECT`，查看各仓库的包名、原始版本和状态。需要关注指定仓库时追加 `--expect 仓库ID` |

`--repology` 要求本次结果里只有一个产品和一个上游版本。多产品工作区可以逐个运行 `relship-lab distribution versions PROJECT --version VERSION`。仓库里的版本相同，无法据此判断文件内容相同。也可以只查一个公开项目，不需要本地构建。

```sh
relship-lab distribution versions https://repology.org/project/navi/versions
```

读清单时先看“本地包”，点文件名核对包内路径和摘要。再看 GitHub 同名附件的大小与摘要，最后看“软件仓库”里的版本。

在 [git-cliff 2.14.2 实测](distribution.md#read-a-real-comparison)中，ARM64 归档与上游同名，本地有 7,290,844 字节，上游有 7,181,645 字节。另行下载上游包核对后发现，13 个文件里有 10 个内容相同，三个程序的摘要都不同。即使有仓库提供 2.14.2，也不能把这份本地包算成已发布。

更多用法见[配置手册](engine.md)、[分发清单](distribution.md)。要构建 relship 自身的 Linux deb、rpm 和 tar.gz，请看[本项目打包指南](linux-self-release.md)。
