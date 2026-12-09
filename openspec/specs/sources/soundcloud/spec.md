# sources/soundcloud Specification

## Purpose
SoundCloud 音源（`SoundCloudMusicClient`）：client_id 从首页脚本动态抓取并缓存，只取 progressive 直链，歌单解析要求 soundcloud 域名并走 resolve 接口。依据 `src-tauri/src/sources/soundcloud.rs`。

## Requirements

### Requirement: client_id 必须从首页脚本抓取并缓存

必须拉取 SoundCloud 首页、倒序检查脚本，用正则 `client_id: "([0-9a-zA-Z]{32})"` 抓取 client_id 并缓存；抓不到时搜索返回空列表。

#### Scenario: 抓取成功
- **WHEN** 首页脚本中匹配到 client_id
- **THEN** 缓存并用于后续请求

#### Scenario: 抓取失败
- **WHEN** 首页脚本中匹配不到 client_id
- **THEN** 返回空列表，不报错

### Requirement: 搜索必须走 api-v2 搜索接口

搜索必须请求 `api-v2.soundcloud.com/search/tracks` 并携带 client_id；数量参数取 `ctx.limit.clamp(1, 100)`。

#### Scenario: 关键词搜索
- **WHEN** 以关键词调用 `search`
- **THEN** 请求搜索接口并解析返回曲目

### Requirement: 只保留 progressive 直链

必须只取 progressive 类型的地址，跳过 HLS 与 `ctr-`、`cbc-` 加密流；地址需通过 `http::probe` 且扩展名在音频白名单内，否则丢弃。

#### Scenario: progressive 可用
- **WHEN** 曲目提供 progressive 地址且 probe 通过
- **THEN** 该首保留

#### Scenario: 仅 HLS 或加密流
- **WHEN** 曲目只有 HLS 或 `ctr-`/`cbc-` 流
- **THEN** 该首被丢弃

### Requirement: 歌单解析必须校验域名并走 resolve

`parse_playlist` 必须在 host 以 `soundcloud.com` 或 `sndcdn.com` 结尾时解析，并请求 `api-v2.soundcloud.com/resolve` 取得歌单曲目；host 不符时返回空列表。

#### Scenario: soundcloud 链接
- **WHEN** 传入 soundcloud 域名下的链接
- **THEN** 通过 resolve 解析并取回曲目

#### Scenario: 非 soundcloud 链接
- **WHEN** 传入的链接 host 不匹配
- **THEN** 返回空列表

### Requirement: 请求失败必须降级为空而非报错

除全部请求都失败外，音源不得返回错误；抓不到 client_id、取不到曲目等情形都返回空列表。

#### Scenario: 部分请求失败
- **WHEN** 部分请求失败但仍有可用数据
- **THEN** 返回可用结果，不返回错误

### Requirement: 本音源不提供歌词

构建歌曲时不得设置 `song.lyric`。

#### Scenario: 搜索结果
- **WHEN** 返回歌曲
- **THEN** `lyric` 为空

### Requirement: 构建过程必须并发且保序

歌曲构建并发度必须为 4，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 4 构建并保持原始顺序
