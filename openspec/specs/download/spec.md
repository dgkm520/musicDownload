# download Specification

## Purpose
下载命令与落盘规则：文件名构造、同名覆盖、响应校验、流式写盘、最小体积校验、歌词落盘、并发与进度事件。依据 `src-tauri/src/commands.rs:104-241`。

## Requirements

### Requirement: 文件名必须按约定拼接并清理

文件名 base 必须是「歌名-歌手」拼接，专辑非空时追加「-专辑」，歌曲 ID 非空时追加「-歌曲ID」，再经 `sanitize_filename` 清理；扩展名取 `song.ext`，为空时用 `mp3`。

#### Scenario: 只有歌名与歌手
- **WHEN** 歌曲的专辑与 identifier 都为空
- **THEN** 文件名为 `{歌名}-{歌手}.{ext}`

#### Scenario: 含专辑与歌曲 ID
- **WHEN** 专辑与 identifier 都非空
- **THEN** 文件名为 `{歌名}-{歌手}-{专辑}-{歌曲ID}.{ext}`

#### Scenario: 扩展名缺失
- **WHEN** `song.ext` 为空或全空白
- **THEN** 使用 `mp3` 作为扩展名

### Requirement: 同名文件必须覆盖

落盘前若目标路径已存在，必须先删除该文件再写入。

#### Scenario: 重复下载同名歌曲
- **WHEN** 目标目录已存在同名文件
- **THEN** 旧文件被删除并由新下载内容覆盖

### Requirement: 下载请求必须注入歌曲自带的请求头

必须使用 `http::DOWNLOAD_CLIENT` 发起请求，并把 `song.headers` 逐条注入请求头。

#### Scenario: 音源要求特定请求头
- **WHEN** `song.headers` 含音源要求的头
- **THEN** 下载请求携带这些头

### Requirement: 响应必须通过状态码与内容类型校验

响应状态码非 2xx 时必须返回错误「HTTP {状态码}」；`Content-Type` 以 `text/` 开头或包含 `json`、`xml` 时必须返回错误「返回的不是音频（{ctype}）」。

#### Scenario: 音源返回 403
- **WHEN** 下载响应状态码为 403
- **THEN** 该首下载失败，错误文本为「HTTP 403」

#### Scenario: 返回 JSON 错误体
- **WHEN** 响应 `Content-Type` 含 `json`
- **THEN** 该首下载失败，错误文本为「返回的不是音频（application/json）」这类形式

### Requirement: 必须流式写盘并校验最小体积

响应体必须按流写入文件并 `flush`；写入总字节小于 10240 时必须删除该文件并返回错误「下载内容过小（{n} 字节），疑似无效地址」。

#### Scenario: 正常下载
- **WHEN** 响应体大于等于 10240 字节
- **THEN** 文件完整落盘并返回该路径

#### Scenario: 下载内容过小
- **WHEN** 写入总字节小于 10240
- **THEN** 已写入的文件被删除，该首失败并给出字节数

### Requirement: 歌词必须写入同目录同名 lrc

`song.lyric` 非空白时，必须在同目录写入 `{base}.lrc`；写歌词失败不得让整首下载失败。

#### Scenario: 有歌词
- **WHEN** `song.lyric` 为非空白文本
- **THEN** 音频文件旁出现同名 `.lrc` 文件

#### Scenario: 写歌词失败
- **WHEN** 写 `.lrc` 时发生 IO 错误
- **THEN** 音频文件仍视为下载成功，错误被忽略

### Requirement: download 命令必须并发下载并汇报进度

`download` 必须先创建保存目录，再以并发度 4 下载全部歌曲；每首完成后必须发出 `dl-progress` 事件，载荷为 `{done, total, current, status}` 且 `status` 恒为 `done`；命令返回 `{success, failed, dir}` 且永不返回 Err。

#### Scenario: 批量下载成功
- **WHEN** 传入多首歌曲且全部成功
- **THEN** 返回 `success` 等于歌曲数、`failed` 为空数组，并按每首完成发出 `dl-progress`

#### Scenario: 部分失败
- **WHEN** 某首下载失败
- **THEN** `failed` 中出现「{歌名} - {歌手}（{错误}）」，`success` 只统计成功数

#### Scenario: 保存目录无法创建
- **WHEN** `create_dir_all` 失败
- **THEN** 立即返回 `success: 0`、`failed: ["无法创建保存目录"]`、`dir` 为传入值

### Requirement: save_song 必须可被命令行探针复用

`save_song` 必须是公开的非命令函数，供 `src/bin/probe.rs` 在 `download` 模式下调用。

#### Scenario: 探针复用落盘逻辑
- **WHEN** `probe` 以 `download` 模式运行
- **THEN** 它调用 `commands::save_song` 完成与命令相同的落盘与校验
