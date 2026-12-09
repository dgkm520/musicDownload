# sources/kuwo Specification

## Purpose
酷我音乐音源（`KuwoMusicClient`）：搜索走 `search.kuwo.cn/r.s` 伪 JSON 接口，下载地址经 anti.s 转换，歌词优先 H5 详情并在限流时回退加密歌词接口，歌单走 H5 playlist 接口。依据 `src-tauri/src/sources/kuwo.rs`。

## Requirements

### Requirement: 搜索响应必须容忍单引号伪 JSON

搜索必须请求 `search.kuwo.cn/r.s`；响应先按标准 JSON 解析，失败时改用 json5 解析，仍失败时返回错误「解析酷我搜索响应失败: {原因}」。

#### Scenario: 伪 JSON 响应
- **WHEN** 响应是单引号形式的伪 JSON
- **THEN** 通过 json5 解析成功

#### Scenario: 两种解析都失败
- **WHEN** 标准 JSON 与 json5 都无法解析
- **THEN** 返回解析失败错误

### Requirement: 下载地址必须经 anti.s 转换并探测

下载地址必须通过 `antiserver.kuwo.cn/anti.s?type=convert_url&format=mp3&response=url&rid=MUSIC_{id}` 获取，并用 `http::probe` 校验，probe 不通过则丢弃该首。

#### Scenario: 转换地址可用
- **WHEN** anti.s 返回的地址 probe 通过
- **THEN** 该首保留

#### Scenario: 转换地址不可用
- **WHEN** probe 失败
- **THEN** 该首被丢弃

### Requirement: 歌词必须优先 H5 详情并回退加密歌词接口

歌词必须先请求 `m.kuwo.cn/newh5/singles/songinfoandlrc` 取 `lrclist`；取不到时回退 `newlyric.kuwo.cn/newlyric.lrc` 加密歌词接口。

#### Scenario: H5 详情有歌词
- **WHEN** H5 详情返回 `lrclist`
- **THEN** `song.lyric` 取自该内容

#### Scenario: H5 详情不可用
- **WHEN** H5 详情取不到歌词
- **THEN** 使用加密歌词接口兜底

### Requirement: H5 详情接口必须重试以应对随机限流

H5 详情接口返回 `data` 为 null 时必须重试，最多 5 次，每次重试前等待 400 毫秒；5 次后仍为 null 时视为取不到详情。

#### Scenario: 首次即成功
- **WHEN** 第一次请求返回非 null 的 `data`
- **THEN** 不再重试

#### Scenario: 持续限流
- **WHEN** 5 次请求的 `data` 都为 null
- **THEN** 视为取不到详情，歌词走兜底路径

### Requirement: 歌单解析必须支持 ID 与链接两种形态

`parse_playlist` 必须支持从 `?id=` 参数或链接末段解析歌单 ID，再请求 `m.kuwo.cn/newh5app/wapi/api/www/playlist/playListInfo`（`rn=100`）取曲目。

#### Scenario: 带 id 参数的链接
- **WHEN** 链接含 `?id=xxx`
- **THEN** 使用该 id 请求歌单接口

#### Scenario: 末段即 ID 的链接
- **WHEN** 链接不含 `id` 参数
- **THEN** 取路径末段作为歌单 ID

### Requirement: 构建过程必须并发且保序

搜索与歌单构建的并发度都必须为 6，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 6 构建并保持原始顺序
