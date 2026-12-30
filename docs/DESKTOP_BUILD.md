# CrossDesk 桌面构建与验收

## 产物与功能开关

默认构建包含纯 Rust `egui/eframe` 前端，不依赖 GTK4 或 libadwaita：

```text
target/release/crossdesk.exe  Windows 图形程序，无控制台窗口
target/release/crossdesk      macOS/Linux 图形程序
target/release/lan-mouse      兼容的 daemon、CLI 与测试子命令
```

构建全部默认产物：

```sh
cargo build --release --bins
```

仅构建 daemon/CLI，不引入 GUI：

```sh
cargo build --release -p lan-mouse --no-default-features
```

`lan-mouse daemon` 与 `lan-mouse cli ...` 保持兼容。`crossdesk` 和默认 feature 下无子命令的 `lan-mouse` 会启动图形控制中心。

## Windows

前置条件：Rust stable MSVC 工具链、Visual Studio 2022 Build Tools。无需 GTK、gvsbuild、MSYS2 或额外 DLL。

```powershell
cargo build --release --bins
./target/release/crossdesk.exe
```

release 的 `crossdesk.exe` 使用 Windows GUI subsystem，双击不会弹出黑色控制台。关闭主窗口后程序继续驻留通知区域；托盘菜单可重新打开窗口或选择“退出 CrossDesk”。明确退出时，GUI 会请求自己启动的 daemon 释放捕获、注入和按键状态，3 秒未结束才强制终止子进程。

### 多平台发布

在 Jenkins 的 `CrossDesk` 任务中选择「带参数构建」。`BRANCH` 默认为 `main`，只允许选择可信的仓库分支。构建开始时从 GitHub 获取提交，所有平台共用同一个 SHA。首次创建任务需要执行一次以加载参数。旧的 `CrossDesk-Windows` 任务单独保留，使用手动上传的源码快照。

| 参数 | 作用 |
| --- | --- |
| WINDOWS / LINUX / ARM64 | 沙盒交叉编译 Windows x64、原生打包 Linux x64、可选交叉编译 Linux ARM64 |
| MACOS | 派发 GitHub Actions，生成同时支持 Intel 和 Apple Silicon 的 ZIP、DMG |
| RELEASE_VERSION | 留空读取 Cargo.toml，指定时必须与包版本相同 |
| TESTS / FAST | 运行协议和 IPC 测试，快速模式使用 thin LTO 和 8 个代码生成单元 |
| PUBLISH / STABLE | 默认预发布，关闭 PUBLISH 只归档。正式版要求 main、完整优化、测试及发布 |

GitHub 上的 `release.yml` 只负责 macOS 构建。Jenkins 按唯一请求编号下载对应产物并检查提交，所有所选平台通过才生成统一校验文件并发布。预发布使用 `preview-版本-构建号`，正式版使用 `v版本`。已有标签不会覆盖。Windows 未签名，macOS 使用临时签名且未公证。Linux DEB 面向 Debian 13。

### 直接在 Jenkins 构建和发布 Windows 快照包

在 [CrossDesk-Windows](http://127.0.0.1:18080/job/CrossDesk-Windows/build?delay=0sec) 选择「Build with Parameters」，保留默认勾选的 `PUBLISH`，点击「Build」。排队成功后即可关闭浏览器和本机。独立发布节点会把安装包、ZIP、源码快照和校验文件上传到 [GitHub Releases](https://github.com/joyboy123456/crossdesk/releases)。取消勾选则仅在 Jenkins 归档。

网页构建使用沙盒 `~/crossdesk-ci/source/` 的最近一次源码快照和基准提交，不会自动拉取 main，也看不到未上传的本地修改。更新快照可双击桌面「CrossDesk 一键打包」或根目录 `Build-Windows.cmd`，这两个入口会同时触发公开发布。打包范围内的未提交源码也会公开，请勿包含密钥。桌面脚本只负责上传、触发、等待和下载，不再调用本地 GitHub CLI。

从仓库根目录可分别进行仅构建和自动发布。

```powershell
./scripts/build-windows.ps1 -Builder sandcf
./scripts/build-windows.ps1 -Builder sandcf -Publish
```

本机需要 Git、OpenSSH、tar 和 PowerShell。脚本上传工作区的 Rust 源文件、Cargo 清单与锁文件、LICENSE、NSIS 模板和打包脚本，包含未提交且未被忽略的源码。请只从可信工作区构建。不会上传 Git 历史、运行时配置或证书。Jenkins 网页的「立即构建」重复使用上次上传的快照，更新源码请重新双击脚本。

流水线运行协议和 IPC 测试，通过 MinGW 编译 Windows x64，检查 PE 架构、运行库依赖和 ZIP 完整性。Jenkins 保留最近 15 次构建记录，SSH 助手将下载副本暂存在构建机的 `~/crossdesk-ci/out/<编号>`。脚本核对 SHA-256 后打开本地 `target/windows/<编号>/`。

- `CrossDesk-Setup-x86_64.exe` 用于安装或覆盖更新。先在托盘选择「退出 CrossDesk」，再安装到原目录。开机自启默认不勾选，已有自启项保持原样。
- `crossdesk-windows-x86_64.zip` 包含 GUI、CLI 和许可证，可解压使用。
- `SHA256SUMS.txt` 用于核对上述两个文件。校验和不提供发布者身份验证，安装包未签名。

预发布标签为 `windows-<版本>-build.<编号>`，指向上传快照时已存在于 GitHub 的本地 HEAD。包含工作区改动的对应源码在单独上传的 `CrossDesk-windows-build-<编号>-source.tar.gz` 中。发布脚本不会推送分支、覆盖已有发布或替换稳定版本。

本机原生打包需要 NSIS 3 和 Windows x64 MSVC 工具链，运行 `./scripts/package-windows.ps1` 即可在 `target/windows/native/` 获取产物。

### 部署和维护 Jenkins

构建机需要 Linux x86_64、Docker Compose 和 SSH。仅对专用、可信的构建机执行。从仓库根目录运行以下命令，首次部署后等控制器和节点就绪再打包。修改 Jenkinsfile 或启动脚本后需重新部署，操作前先等当前任务完成。

```powershell
ssh sandcf 'mountpoint -q /root && mkdir -p crossdesk-ci/ops crossdesk-ci/source && install -d -m 700 -o 1000 -g 1000 crossdesk-ci/ops/auth crossdesk-ci/ops/publish-auth crossdesk-ci/data/{home,work,publish,publish/agent,publish/.jenkins}'
scp "Jenkinsfile" "Jenkinsfile.hybrid" "build-aux/jenkins/*" "build-aux/jenkins/.dockerignore" "sandcf:crossdesk-ci/ops/"
ssh sandcf 'docker compose -f crossdesk-ci/ops/compose.yaml up -d --build --force-recreate'
```

在 sandcf 上，`/root` 是独立的大容量挂载点，`/workspace/crossdesk-ci` 是指向 `/root/crossdesk-ci` 的符号链接。控制器记录保存在 `data/home`，编译缓存保存在 `data/work`，发布节点数据保存在 `data/publish`。部署前用 `df -h /root /workspace` 确认挂载。已有 Docker 命名卷的旧部署需停机迁移三个数据目录后再切换，避免以空目录启动。

首次部署或授权失效时，运行以下命令并按提示在浏览器完成设备登录。发布容器没有系统钥匙串，GitHub CLI 登录保存在发布目录内，文件权限为 0600。仅允许可信管理员管理 Jenkins 和宿主机。编译节点不挂载发布目录，发布节点不运行源码包里的程序。

```powershell
ssh sandcf 'docker compose -f crossdesk-ci/ops/compose.yaml exec -T publisher gh auth login --hostname github.com --git-protocol https --web'
```

控制器只绑定远端回环地址。在本机运行 `ssh -N -L 127.0.0.1:18080:127.0.0.1:18080 sandcf`，保持连接并打开 [Jenkins 项目](http://127.0.0.1:18080/job/CrossDesk-Windows/)。账号为 `admin`，在自己的终端查看初始密码，首次登录后请修改。构建助手使用独立的 API 令牌。

```powershell
ssh sandcf 'docker compose -f crossdesk-ci/ops/compose.yaml exec -T controller cat /var/jenkins_home/secrets/crossdeskAdmin'
```

## macOS

在安装了 Xcode 命令行工具和 Rust stable 的 Mac 上，从仓库根目录运行与发布流程相同的打包脚本。

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
brew install imagemagick librsvg
bash scripts/package-macos.sh
```

产物为：

```text
target/bundle/CrossDesk.app
target/dist/CrossDesk-macos-universal.dmg
target/dist/CrossDesk-macos-universal.zip
```

首次启动时授予“辅助功能”，重新启动后再确认“输入监控”。设置页会轮询权限并在需要时提供“立即重启”。运行期间撤销输入权限会触发安全退出，避免事件捕获残留。`LSUIElement` 使 bundle 以菜单栏应用运行，关闭窗口后可从菜单栏重新打开。

Apple Silicon 和 Intel 共用一个安装包。打开 DMG，将 CrossDesk 拖到 Applications，再从“应用程序”启动。当前使用临时签名，尚未经过 Apple 公证。如果 macOS 拦截已核实来源的安装包，请在“系统设置 → 隐私与安全性”中选择“仍要打开”。

首次连接时如系统询问，请允许访问本地网络。“添加设备”会同时通过可用的 Wi-Fi 和有线网卡查找附近的 CrossDesk 设备。若之前拒绝了请求，请在“系统设置 → 隐私与安全性 → 本地网络”中允许 CrossDesk，再重新扫描。

## 手工验收

Windows：

1. 双击 `CrossDesk.exe`，确认显示主窗口且没有控制台。
2. 关闭窗口，确认托盘仍在；从托盘重新打开。
3. 新增远端设备并拖到左、右、上、下空槽，重启后确认方向保留。
4. 从托盘退出，确认 daemon 结束且输入捕获/注入被释放。

macOS：

1. 启动 `CrossDesk.app`，确认菜单栏驻留和权限入口可用。
2. 授权后使用“立即重启”，确认捕获与注入状态变为已启用。
3. 撤销权限，确认 CrossDesk 安全退出。

双机：

1. Mac 配在 Windows 右侧，从 Windows 右边缘进入 Mac，并从 Mac 左边缘返回。
2. 将 Mac 改到 Windows 左侧，确认方向立即反转。
3. 重启两端，确认方向、授权和设备配置仍保留。
