# sources/jamendo Specification

## Purpose
Jamendo 音源（`JamendoMusicClient`）：搜索走带签名的站内 API，下载地址优先 flac 直链再退其他码率，歌词取 tracks 接口，歌单通过链接正则加 playlists 接口解析。依据 `src-tauri/src/sources/jamendo.rs`。

## Requirements

### Requirement: 请求必须携带 x-jam 签名头

所有 API 请求必须携带 `x-jam-version` 与 `x-jam-call`；`x-jam-call` 必须按 `$sha1(path + rand) * rand ~` 的形式生成（每次请求使用新的随机数）。

#### Scenario: 发起搜索
- **WHEN** 请求 `www.jamendo.com/api/search`
- **THEN** 请求头包含 `x-jam-version` 与按上述规则生成的 `x-jam-call`

### Requirement: 下载地址必须优先 flac 直链并逐档探测

必须先尝试 `prod-1.storage.jamendo.com/download/track/{id}/flac/` 直链，失败时再依次尝试 stream 与 download 的各码率地址，取第一个 probe 通过的地址。

#### Scenario: flac 直链可用
- **WHEN** flac 直链 probe 通过
- **THEN** 使用该地址

#### Scenario: flac 不可用
- **WHEN** flac 直链 probe 失败
- **THEN** 继续尝试其他码率地址

### Requirement: 歌词必须取自 tracks 接口

歌词必须请求 `www.jamendo.com/api/tracks` 并取 `lyrics` 字段。

#### Scenario: 有歌词
- **WHEN** tracks 接口返回 `lyrics`
- **THEN** `song.lyric` 为该内容

### Requirement: 歌单解析必须从链接提取 ID

`parse_playlist` 必须用正则从链接中提取 `/playlist/([^/?#]+)` 作为歌单 ID，再请求 `www.jamendo.com/api/playlists` 取曲目。

#### Scenario: 歌单链接
- **WHEN** 传入含 `/playlist/{id}` 的链接
- **THEN** 解析出 ID 并拉取歌单曲目

### Requirement: 构建过程必须并发且保序

搜索与歌单构建的并发度都必须为 5，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 5 构建并保持原始顺序
