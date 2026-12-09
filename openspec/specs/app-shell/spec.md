# app-shell Specification

## Purpose
Tauri 应用外壳：模块导出、插件与命令注册、窗口与内容安全策略、能力授权，以及发布构建下的控制台行为。依据 `src-tauri/src/lib.rs`、`src-tauri/src/main.rs`、`src-tauri/tauri.conf.json`、`src-tauri/capabilities/default.json`。

## Requirements

### Requirement: 应用必须经由 musicdownload_lib::run 启动并注册全部命令

`run()` 必须用 `tauri::Builder::default()` 构建应用，注册 `tauri_plugin_dialog` 插件，并通过 `invoke_handler` 注册 12 个命令：`list_sources`、`search`、`download`、`default_dir`、`pick_dir`、`reveal`、`app_version`、`check_update`、`download_update`、`install_update`、`list_releases`、`open_url`。

#### Scenario: 启动后命令全部可用
- **WHEN** 应用启动完成
- **THEN** 上述 12 个命令都处于已注册状态，可被前端 `invoke` 调用

#### Scenario: 只加载对话框插件
- **WHEN** 应用启动
- **THEN** 只注册 `tauri_plugin_dialog`，不注册其他 Tauri 插件

#### Scenario: 不使用自定义 setup 与托管状态
- **WHEN** 应用启动
- **THEN** 不执行 `.setup()`、不调用 `.manage()`、不注册自定义中间件

### Requirement: 主窗口必须按 tauri.conf.json 创建

主窗口标题必须是「🎵 音乐下载器」，默认尺寸 1200×800，最小尺寸 1000×700，并居中显示。

#### Scenario: 打开主窗口
- **WHEN** 应用启动
- **THEN** 出现标题为「🎵 音乐下载器」、1200×800 且不小于 1000×700 的居中窗口

### Requirement: 必须启用 withGlobalTauri

`app.withGlobalTauri` 必须为 `true`，使前端可通过 `window.__TAURI__.core.invoke` 与 `window.__TAURI__.event.listen` 访问后端。

#### Scenario: 前端读取注入的全局对象
- **WHEN** 页面脚本执行
- **THEN** `window.__TAURI__` 可用

### Requirement: 内容安全策略必须限定资源来源

CSP 必须为 `default-src 'self'; img-src 'self' data: https: http:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src ipc: http://ipc.localhost`。

#### Scenario: 封面图可从 http 或 https 加载
- **WHEN** 结果列表渲染封面图且地址为 http 或 https
- **THEN** 图片请求不被 CSP 阻止

#### Scenario: IPC 调用可用
- **WHEN** 前端调用 `invoke`
- **THEN** 请求可通过 `ipc:` 与 `http://ipc.localhost` 发出

#### Scenario: 外部脚本被阻止
- **WHEN** 页面尝试加载非 `self` 来源的脚本
- **THEN** 该脚本被 CSP 拒绝

### Requirement: 前端资源必须来自 ui 目录

`build.frontendDist` 必须指向 `../ui`，静态前端在编译期嵌入产物。

#### Scenario: 改动 ui 后重新编译生效
- **WHEN** 修改 `ui/` 下的文件并重新构建
- **THEN** 新构建产物内嵌更新后的前端资源

### Requirement: 能力授权必须限定为默认窗口的 core:default

`src-tauri/capabilities/default.json` 必须只对 `main` 窗口授予 `core:default` 权限，不额外授予插件权限。

#### Scenario: 权限清单检查
- **WHEN** 读取 capabilities 配置
- **THEN** 只有 `default.json`，其 `windows` 为 `["main"]`、`permissions` 为 `["core:default"]`

### Requirement: 发布构建必须不弹出控制台窗口

`main.rs` 必须在非 debug 构建下启用 `windows_subsystem = "windows"`。

#### Scenario: 以发布版启动
- **WHEN** 以 release 构建的 exe 启动
- **THEN** 不出现独立控制台窗口
