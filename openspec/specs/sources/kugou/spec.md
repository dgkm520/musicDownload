# sources/kugou Specification

## Purpose
酷狗音乐音源（`KugouMusicClient`）：搜索优先 web v2 接口并回退移动端 v3 接口，显式过滤付费曲目，下载地址取自 trackercdn 并逐个探测，歌词走 KRC 搜索与下载接口，歌单解析需要签名。依据 `src-tauri/src/sources/kugou.rs`。

## Requirements

### Requirement: 搜索必须优先 web v2 接口并回退移动端

搜索必须先请求 `songsearch.kugou.com/song_search_v2`，失败时回退 `mobilecdn.kugou.com/api/v3/search/song`；数量参数取 `ctx.limit.clamp(1, 100)`。

#### Scenario: web 接口可用
- **WHEN** web v2 接口返回结果
- **THEN** 使用该结果

#### Scenario: web 接口失败
- **WHEN** web v2 接口请求失败
- **THEN** 改用移动端 v3 接口

### Requirement: 必须过滤付费曲目

web 接口返回的条目必须满足 `Privilege <= 8`；详情中 `pay_type` 大于 0 的曲目必须直接放弃，因为付费曲目取不到下载地址。

#### Scenario: 免费曲目
- **WHEN** 条目 `Privilege` 小于等于 8 且 `pay_type` 为 0
- **THEN** 该首进入构建流程

#### Scenario: 付费曲目
- **WHEN** `pay_type` 大于 0
- **THEN** 该首被放弃

### Requirement: 下载地址必须逐个探测

候选地址来自 `trackercdn.kugou.com`（`key` 为 `md5(hash + "kgcloudv2")`，旧版为 `md5(hash + "kgcloud")`），必须逐个 probe，取第一个可用的地址。

#### Scenario: 首个候选可用
- **WHEN** 第一个候选地址 probe 通过
- **THEN** 使用该地址

#### Scenario: 候选都不可用
- **WHEN** 所有候选地址 probe 都失败
- **THEN** 该首被丢弃

### Requirement: 歌词必须走 KRC 搜索与下载接口

歌词必须先请求 `krcs.kugou.com/search` 得到歌词 ID 与 accesskey，再请求 `lyrics.kugou.com/download` 取 base64 内容并解码。

#### Scenario: 有歌词
- **WHEN** KRC 搜索命中且下载成功
- **THEN** `song.lyric` 为解码后的文本

### Requirement: 歌单解析必须携带签名

`parse_playlist` 必须请求 `gatewayretry.kugou.com/v2/get_other_list_file`，并附带 `signature = md5(secret + 排序后的查询串 + secret)`。

#### Scenario: 歌单链接
- **WHEN** 传入酷狗歌单链接
- **THEN** 解析歌单 ID 并以签名请求取回曲目

### Requirement: 构建过程必须并发且保序

歌曲构建并发度必须为 4，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 4 构建并保持原始顺序
