# sources/fivesing Specification

## Purpose
5sing 音源（`FiveSingMusicClient`）：搜索走 5sing 站内 JSON 接口，按 sq/hq/lq 逐档取可下载地址，歌词取 newget 接口并由歌词时间戳反推时长，歌单解析靠抓取页面 HTML。依据 `src-tauri/src/sources/fivesing.rs`。

## Requirements

### Requirement: 搜索必须走 5sing 站内搜索接口

搜索必须请求 `search.5sing.kugou.com/home/json`，请求头带 Referer；搜索请求不携带每页数量参数。

#### Scenario: 关键词搜索
- **WHEN** 以关键词调用 `search`
- **THEN** 请求站内搜索接口并解析返回的曲目

### Requirement: 下载地址必须按 sq、hq、lq 逐档探测

必须通过 `mobileapi.5sing.kugou.com/song/getSongUrl` 按 `sq` → `hq` → `lq` 的顺序取地址，取第一个 probe 通过且扩展名非空的档位。

#### Scenario: 高音质可用
- **WHEN** `sq` 档地址 probe 通过
- **THEN** 使用 `sq` 档地址

#### Scenario: 高音质不可用
- **WHEN** `sq` 档 probe 失败
- **THEN** 继续尝试 `hq`，再尝试 `lq`

### Requirement: 歌词必须取自 newget 接口并用于反推时长

歌词必须取自 `mobileapi.5sing.kugou.com/song/newget` 的 `dynamicWords`；时长需由歌词中的最大时间戳反推。

#### Scenario: 有歌词
- **WHEN** newget 返回 `dynamicWords`
- **THEN** `song.lyric` 为该内容，`duration` 由最大时间戳换算

### Requirement: 歌单解析必须抓取页面 HTML

`parse_playlist` 必须先从链接解析歌单 ID（无法解析时返回错误），再抓取页面 HTML，按 `<li` 分块并用 `songinfo`、`songid`、`songkind` 正则提取曲目；页面改为前端渲染导致取不到曲目时返回空列表。

#### Scenario: 页面含曲目
- **WHEN** 页面 HTML 中能匹配到曲目信息
- **THEN** 解析出曲目并按数量上限构建

#### Scenario: 页面前端渲染
- **WHEN** 页面 HTML 中匹配不到曲目
- **THEN** 返回空列表

### Requirement: 构建过程必须并发且保序

搜索与歌单构建的并发度都必须为 5，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 5 构建并保持原始顺序
