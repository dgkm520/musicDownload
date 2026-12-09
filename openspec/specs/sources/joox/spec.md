# sources/joox Specification

## Purpose
Joox 音源（`JooxMusicClient`）：搜索走 openjoox 搜索接口，详情接口需要 md5 签名与硬编码 uid/usk，下载地址优先官方地址再退第三方接口，歌词为 base64 编码，歌单通过页面 `__NEXT_DATA__` 解析。依据 `src-tauri/src/sources/joox.rs`。

## Requirements

### Requirement: 搜索必须走 openjoox 搜索接口

搜索必须请求 `cache.api.joox.com/openjoox/v2/search_type`，数量参数取 `ctx.limit.clamp(1, 100)`。

#### Scenario: 关键词搜索
- **WHEN** 以关键词调用 `search`
- **THEN** 请求搜索接口并解析返回曲目

### Requirement: 详情接口必须带签名与固定请求头

曲目详情必须请求 `cache.api.joox.com/openjoox2/v1/track/{id}`，其中 `secret` 为 `md5(SALT + 按插入序拼接的参数串)`，参数包含硬编码的 `uid` 与 `usk`；请求头包含硬编码的 `x-forwarded-for`。

#### Scenario: 取详情
- **WHEN** 构建单曲
- **THEN** 详情请求带 `secret`、`uid`、`usk` 与固定的 `x-forwarded-for`

### Requirement: 下载地址必须优先官方再退第三方

必须优先使用官方的 `play_url_list` / `refrain_url` 并用 probe 校验；官方地址不可用时改用 gdstudio 第三方接口（两个 host，签名取 `md5(时间|host|版本|id)` 的后 8 位大写）。

#### Scenario: 官方地址可用
- **WHEN** 官方地址 probe 通过
- **THEN** 使用官方地址

#### Scenario: 官方地址不可用
- **WHEN** 官方地址 probe 失败
- **THEN** 依次尝试 gdstudio 的两个 host

### Requirement: 歌词必须解码 base64 内容

歌词必须取详情返回的 `lrc_content` 并做 base64 解码。

#### Scenario: 有歌词
- **WHEN** 详情返回 `lrc_content`
- **THEN** `song.lyric` 为解码后的文本

### Requirement: 歌单解析必须读取页面 __NEXT_DATA__

`parse_playlist` 必须抓取歌单页面 HTML，用正则取出 `__NEXT_DATA__`，再从 `props.pageProps.allPlaylistTracks.tracks.items` 取曲目；缺少 `__NEXT_DATA__` 或结构异常时返回错误。

#### Scenario: 页面含数据
- **WHEN** 页面含 `__NEXT_DATA__` 且结构完整
- **THEN** 解析出曲目并按数量上限构建

#### Scenario: 页面无数据
- **WHEN** 页面找不到 `__NEXT_DATA__`
- **THEN** 返回错误「Joox 歌单页未找到 __NEXT_DATA__: {url}」

### Requirement: 构建过程必须并发且保序

搜索与歌单构建的并发度都必须为 5，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 5 构建并保持原始顺序
