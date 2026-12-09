# song-model Specification

## Purpose
歌曲数据模型：字段构成、序列化命名、默认值、构造方式与可下载性判定。依据 `src-tauri/src/song.rs`。

## Requirements

### Requirement: Song 必须包含 18 个字段并以 camelCase 序列化

`Song` 必须包含 `source`、`root_source`、`song_name`、`singers`、`album`、`ext`、`file_size`、`file_size_bytes`、`duration`、`duration_s`、`bitrate`、`codec`、`cover_url`、`lyric`、`download_url`、`headers`、`identifier`、`protocol`，并使用 `#[serde(rename_all = "camelCase", default)]`。

#### Scenario: 前端读取字段
- **WHEN** 后端把 `Song` 序列化给前端
- **THEN** 字段名以 camelCase 出现，例如 `songName`、`downloadUrl`、`coverUrl`

#### Scenario: 缺字段的反序列化
- **WHEN** 反序列化时缺少部分字段
- **THEN** 缺失字段取默认值，不报错

### Requirement: Song::new 必须只设置来源与协议

`Song::new(source)` 必须只设置 `source` 与 `protocol`（值为 `HTTP`），其余字段取默认值。

#### Scenario: 构造新歌曲
- **WHEN** 音源调用 `Song::new("KuwoMusicClient")`
- **THEN** 得到 `source = "KuwoMusicClient"`、`protocol = "HTTP"`、其余字段为默认值的对象

### Requirement: valid 必须判定歌曲是否可下载

`valid()` 必须在 `download_url` 以 `http` 开头、`ext` 非空且 `ext` 不等于 `NULL` 时返回 true，否则返回 false。

#### Scenario: 地址与扩展名齐备
- **WHEN** `download_url` 以 `http` 开头且 `ext` 为 `mp3`
- **THEN** `valid()` 返回 true

#### Scenario: 扩展名为 NULL
- **WHEN** `ext` 为 `NULL`
- **THEN** `valid()` 返回 false

#### Scenario: 地址不是 http
- **WHEN** `download_url` 不以 `http` 开头
- **THEN** `valid()` 返回 false

### Requirement: headers 必须承载下载所需请求头

`headers` 必须是 `HashMap<String, String>`，下载时逐条注入请求。

#### Scenario: 音源附加请求头
- **WHEN** 音源在 `headers` 中放入鉴权或防盗链头
- **THEN** 下载请求携带这些头

### Requirement: 协议常量必须固定为 HTTP

`PROTOCOL_HTTP` 必须等于 `"HTTP"`，并被 `Song::new` 用作默认协议值。

#### Scenario: 默认协议
- **WHEN** 通过 `Song::new` 构造歌曲
- **THEN** `protocol` 字段为 `"HTTP"`
