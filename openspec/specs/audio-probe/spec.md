# audio-probe Specification

## Purpose
下载地址探测：判定地址是否可用、推断音频扩展名与文件大小。探测永不返回错误，所有失败都体现在 `Probe` 的 `ok` 与 `reason` 中。依据 `src-tauri/src/http.rs:147-376`。

## Requirements

### Requirement: probe 必须返回结构化结果且永不报错

`probe(url, extra_headers)` 必须返回 `Probe { ok, final_url, ext, size, content_type, status, reason }`，任何网络或解析失败都通过 `ok = false` 与 `reason` 表达。

#### Scenario: 探测成功
- **WHEN** 地址可下载且能识别音频类型
- **THEN** `ok` 为 true，`ext` 非空，`reason` 说明成功路径

#### Scenario: 网络失败
- **WHEN** 请求发送失败
- **THEN** `ok` 为 false，`reason` 包含失败原因，不抛错

### Requirement: 非法地址必须直接判定失败

地址不以 `http` 开头时必须立即返回 `ok = false`、`reason` 为「URL 非法」。

#### Scenario: 非 http 地址
- **WHEN** 传入 `ftp://example.com/a.mp3`
- **THEN** `ok` 为 false，`reason` 为「URL 非法」

### Requirement: 必须先 HEAD 再回退带 Range 的 GET

探测必须先发 HEAD 请求：状态成功且能推出扩展名时返回 `ok = true`、`reason` 为「HEAD 探测成功」；否则记录 `reason` 为「HEAD 返回 {状态码}」并继续发带 `Range: bytes=0-8191` 的 GET。

#### Scenario: HEAD 即可判定
- **WHEN** HEAD 成功且响应头能推出扩展名
- **THEN** 直接返回成功，不再发 GET

#### Scenario: HEAD 不支持
- **WHEN** HEAD 返回非 2xx
- **THEN** 继续走 GET 探测

### Requirement: GET 探测必须接受 200 与 206 并只读首块

GET 响应状态必须是成功或 206，否则 `ok = false`、`reason` 为「GET 返回 {状态码}」；成功时只读取首个数据块作为嗅探样本。

#### Scenario: 服务端支持 Range
- **WHEN** GET 返回 206
- **THEN** 继续嗅探样本

#### Scenario: GET 返回 403
- **WHEN** GET 返回 403
- **THEN** `ok` 为 false，`reason` 为「GET 返回 403」

### Requirement: 扩展名必须按优先级推断

HEAD 路径的优先级必须是 URL → final_url → Content-Disposition → Content-Type；GET 路径的优先级必须是 URL → final_url → Content-Type → 样本魔数嗅探，且当样本前 64 字符含 `<html`、`<!doctype` 或以 `{` 开头时放弃嗅探。

#### Scenario: URL 带扩展名
- **WHEN** 地址末段为 `song.flac`
- **THEN** `ext` 为 `flac`

#### Scenario: 样本是 HTML 页面
- **WHEN** 样本以 `<!doctype html` 开头且无其他线索
- **THEN** `ok` 为 false，`reason` 为「无法识别音频类型 (…)」

### Requirement: m3u8 必须视为可用并标注为 HLS

识别为 `m3u8` 时必须返回 `ok = true`、`ext = m3u8`、`reason` 为「HLS 播放列表」。

#### Scenario: HLS 播放列表
- **WHEN** 响应为 `#EXTM3U` 播放列表
- **THEN** `ok` 为 true，`reason` 为「HLS 播放列表」

### Requirement: 文件大小必须从响应头推导

`size` 必须优先取 `Content-Length`，其次取 `Content-Range` 斜杠后的总数，都取不到时为 0。

#### Scenario: Range 响应
- **WHEN** 响应只有 `Content-Range: bytes 0-8191/12345678`
- **THEN** `size` 为 12345678

#### Scenario: 无长度信息
- **WHEN** 响应既无 `Content-Length` 也无 `Content-Range`
- **THEN** `size` 为 0

### Requirement: 音频扩展名白名单与魔数嗅探必须固定

`is_audio_ext` 必须只接受 20 个扩展名（mp3、flac、m4a、aac、wav、ogg、opus、ape、wma、mgg、mflac、qmcflac、kgm、ncm、m4b、aiff、dsf、dff、mka、webm）；`ext_from_url` 必须拒绝长度超过 5 或含 `/` 的末段；`sniff_ext` 必须按 ID3 或 0xFFEx → mp3、fLaC → flac、OggS → ogg、RIFF+WAVE → wav、`ftyp` → m4a、`#EXTM3U` → m3u8 判定。

#### Scenario: 末段过长
- **WHEN** URL 末段为 `abc.verylongext`
- **THEN** 不从 URL 推断扩展名

#### Scenario: 魔数识别
- **WHEN** 样本前 4 字节为 `fLaC`
- **THEN** `sniff_ext` 返回 `flac`

### Requirement: resolve_final_url 必须返回重定向后的地址

`resolve_final_url` 必须在 HEAD 成功时返回 `resp.url()`，否则原样返回传入地址。

#### Scenario: 存在重定向
- **WHEN** HEAD 请求被重定向到新地址且最终状态成功
- **THEN** 返回最终地址

#### Scenario: HEAD 失败
- **WHEN** HEAD 请求失败或状态非成功
- **THEN** 返回原始地址
