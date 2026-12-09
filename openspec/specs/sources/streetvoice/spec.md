# sources/streetvoice Specification

## Purpose
StreetVoice 音源（`StreetVoiceMusicClient`）：搜索抓取站内搜索页 HTML，下载地址优先推导同域直链 mp3 再回退 HLS，歌词取歌曲详情接口，歌单按页码翻页并去重。依据 `src-tauri/src/sources/streetvoice.rs`。

## Requirements

### Requirement: 搜索必须抓取站内搜索页

搜索必须请求 `www.streetvoice.cn/search/`，请求头带 Referer 与 `x-requested-with`；站内搜索固定每页 10 条，最多翻 10 页以满足数量参数。

#### Scenario: 数量超过一页
- **WHEN** `ctx.limit` 大于 10
- **THEN** 按每页 10 条翻页，最多 10 页

#### Scenario: 数量不超过一页
- **WHEN** `ctx.limit` 小于等于 10
- **THEN** 只请求一页

### Requirement: 下载地址必须优先直链再回退 HLS

必须先由 HLS 地址推导同域直链 `<stem>.mp3` 并 probe 校验；直链不可用时回退 HLS 分片列表，此时 `protocol` 与 `file_size` 都标记为 `HLS`。

#### Scenario: 直链可用
- **WHEN** 推导出的直链 probe 通过
- **THEN** 使用直链，`protocol` 为 `HTTP`

#### Scenario: 仅 HLS 可用
- **WHEN** 直链 probe 失败
- **THEN** 回退 HLS，`protocol` 与 `file_size` 均为 `HLS`

### Requirement: 歌词必须取自歌曲详情接口

歌词必须请求 `www.streetvoice.cn/api/v5/song/{id}` 并取 `lyrics` 字段。

#### Scenario: 有歌词
- **WHEN** 详情接口返回 `lyrics`
- **THEN** `song.lyric` 为该内容

### Requirement: 歌单解析必须校验域名并翻页去重

`parse_playlist` 必须在 host 以 `streetvoice.cn` 或 `streetvoice.com` 结尾时解析，最多翻 20 页（后续页追加 `page=` 参数），并按歌曲 ID 去重；host 不符时返回空列表。

#### Scenario: 歌单曲目超过一页
- **WHEN** 歌单曲目超过单页数量
- **THEN** 追加 `page=` 继续翻页，最多 20 页并去重

#### Scenario: 非 streetvoice 链接
- **WHEN** 传入的链接 host 不匹配
- **THEN** 返回空列表

### Requirement: 构建过程必须并发且保序

歌曲构建并发度必须为 5，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 5 构建并保持原始顺序
