# save-directory Specification

## Purpose
保存目录相关命令：默认目录推导、系统目录选择框、在文件管理器中打开路径。依据 `src-tauri/src/commands.rs:243-293`。

## Requirements

### Requirement: default_dir 必须按平台给出默认保存目录

macOS 必须返回 `$HOME/Music/MusicDownload`；其他平台必须返回可执行文件所在目录（取不到时回退当前目录）下的 `已下载音乐`；命令必须尝试创建该目录且忽略创建失败。

#### Scenario: macOS 默认目录
- **WHEN** 在 macOS 上调用 `default_dir`
- **THEN** 返回 `$HOME/Music/MusicDownload`

#### Scenario: Windows 默认目录
- **WHEN** 在 Windows 上调用 `default_dir`
- **THEN** 返回 exe 所在目录下的 `已下载音乐`

#### Scenario: 目录创建失败
- **WHEN** 目标目录无法创建
- **THEN** 仍返回该路径字符串，不报错

### Requirement: pick_dir 必须打开系统目录选择框

`pick_dir` 必须通过对话框插件打开文件夹选择框；`current` 非空白时必须预置为起始目录；用户取消时返回 `None`。

#### Scenario: 传入当前目录
- **WHEN** `current` 为非空白路径
- **THEN** 选择框从该目录开始

#### Scenario: 用户取消
- **WHEN** 用户关闭或取消选择框
- **THEN** 命令返回 `null`

#### Scenario: 选定目录
- **WHEN** 用户选中一个目录
- **THEN** 命令返回该目录的字符串路径

### Requirement: reveal 必须用平台命令打开路径

`reveal` 必须按平台调用 `explorer`（Windows）、`open`（macOS）、`xdg-open`（其他），命令无返回值且忽略启动失败。

#### Scenario: Windows 打开目录
- **WHEN** 在 Windows 上调用 `reveal`
- **THEN** 以 `explorer <path>` 启动进程

#### Scenario: macOS 打开目录
- **WHEN** 在 macOS 上调用 `reveal`
- **THEN** 以 `open <path>` 启动进程

#### Scenario: 启动失败
- **WHEN** 外部命令无法启动
- **THEN** 命令静默返回，不向前端报错
