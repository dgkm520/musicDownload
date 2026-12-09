# probe-cli Specification

## Purpose
命令行探针：在不启动界面的情况下验证单个音源的搜索、歌单解析与真实落盘。依据 `src-tauri/src/bin/probe.rs`。

## Requirements

### Requirement: 必须按位置参数解析音源、关键词、数量与模式

第 1 个参数为音源 ID（默认 `KuwoMusicClient`），第 2 个为关键词或歌单链接（默认 `周杰伦`），第 3 个为数量（默认 5），第 4 个为模式（默认 `search`）。

#### Scenario: 缺省参数
- **WHEN** 不带任何参数运行
- **THEN** 使用 `KuwoMusicClient`、`周杰伦`、5、`search`

#### Scenario: 指定音源与数量
- **WHEN** 运行 `probe -- KuwoMusicClient 周杰伦 3`
- **THEN** 以数量 3 调用该音源的搜索

### Requirement: playlist 模式必须走歌单解析

模式等于 `playlist` 时必须调用 `sources::parse_playlist`，其余模式（含 `download`）都走 `sources::search`。

#### Scenario: 歌单模式
- **WHEN** 第 4 个参数为 `playlist`
- **THEN** 把第 2 个参数当作歌单链接解析

#### Scenario: download 模式
- **WHEN** 第 4 个参数为 `download`
- **THEN** 先执行搜索，再对第一首落盘

### Requirement: 必须输出可核对的歌曲摘要

成功时必须先输出 `{source} => {n} songs`，再为每首输出三行：摘要行（序号、扩展名、歌名、歌手、专辑、体积、时长、封面、ID）、`url:` 行、`lyric: N chars` 行。

#### Scenario: 搜索成功
- **WHEN** 音源返回 n 首歌曲
- **THEN** 首行为 `{source} => {n} songs`，随后每首三行摘要

### Requirement: download 模式必须真实落盘第一首

`download` 模式必须取结果的第一首，调用 `commands::save_song` 写入系统临时目录下的 `musicdownload_probe`，并打印路径与字节数；失败时打印 `download failed: {错误}`。

#### Scenario: 落盘成功
- **WHEN** 第一首可下载
- **THEN** 打印 `downloaded => {路径} ({字节数} bytes)`

#### Scenario: 落盘失败
- **WHEN** `save_song` 返回错误
- **THEN** 打印 `download failed: {错误}`，进程不退出非零

### Requirement: 音源级错误必须以非零码退出

音源返回错误时必须向标准错误输出 `{source} failed: {错误}` 并以退出码 1 结束。

#### Scenario: 音源失败
- **WHEN** `sources::search` 返回 Err
- **THEN** 标准错误输出失败信息且退出码为 1
