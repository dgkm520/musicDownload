# sources/soda Specification

## Purpose
汽水音乐音源（`SodaMusicClient`）：搜索走未签名的 luna 接口，直链与歌词来自抖音分享页内嵌的 `_ROUTER_DATA`，加密或无地址的曲目直接丢弃，歌单按游标翻页。依据 `src-tauri/src/sources/soda.rs`。

## Requirements

### Requirement: 搜索必须走未签名的 luna 接口

搜索必须请求 `api.qishui.com/luna/pc/search/all`，查询串带固定的 `aid`、`iid`、`device_id` 常量，不做签名。

#### Scenario: 关键词搜索
- **WHEN** 以关键词调用 `search`
- **THEN** 请求 luna 搜索接口并带固定设备参数

### Requirement: 直链与歌词必须取自分享页

下载地址与歌词必须从 `music.douyin.com/qishui/share/track?track_id={id}` 分享页中用正则取出 `_ROUTER_DATA` JSON 后解析。

#### Scenario: 分享页含数据
- **WHEN** 分享页中能匹配到 `_ROUTER_DATA`
- **THEN** 从中解析出直链与歌词

#### Scenario: 分享页无数据
- **WHEN** 匹配不到 `_ROUTER_DATA`
- **THEN** 该首视为无可用地址

### Requirement: 加密或不可用曲目必须丢弃

`status_code` 非 0、`encrypt` 为 true（需 play_auth 解密）或地址 probe 失败的曲目必须丢弃。

#### Scenario: 加密曲目
- **WHEN** 条目 `encrypt` 为 true
- **THEN** 该首被丢弃

#### Scenario: 状态码异常
- **WHEN** 条目 `status_code` 非 0
- **THEN** 该首被丢弃

### Requirement: 歌词必须由句子结构转换为 LRC

歌词必须把 `lyrics.sentences` 转换为 LRC 文本后写入 `song.lyric`。

#### Scenario: 有歌词
- **WHEN** 分享页数据含 `lyrics.sentences`
- **THEN** `song.lyric` 为转换后的 LRC 文本

### Requirement: 歌单解析必须按游标翻页

`parse_playlist` 必须解析歌单 ID，请求 `api.qishui.com/luna/pc/playlist/detail` 并以 `cursor` 与 `cnt` 翻页，直到达到数量上限或取完。

#### Scenario: 歌单曲目超过一页
- **WHEN** 歌单曲目数大于单页数量
- **THEN** 按游标继续翻页直到达到上限

### Requirement: 构建过程必须并发且保序

歌曲构建并发度必须为 4，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 4 构建并保持原始顺序
