# sources/apple Specification

## Purpose
苹果音乐音源（`AppleMusicClient`）：以匿名可用链路抓取前端 developer token，访问 amp-api 目录搜索与目录歌单，只取官方 30 秒 preview。依据 `src-tauri/src/sources/apple.rs`。

## Requirements

### Requirement: 搜索必须走 amp-api 目录搜索接口

搜索必须请求 `amp-api.music.apple.com` 的 `/v1/catalog/{storefront}/search`，storefront 固定为 `us`，并携带 `Authorization: Bearer {developer token}`。

#### Scenario: 关键词搜索
- **WHEN** 以关键词调用 `search`
- **THEN** 请求 catalog 搜索接口并带上 Bearer token

### Requirement: developer token 必须从首页脚本抓取并缓存

必须从 Apple Music 首页的 `index.js` 中抓取前端 developer token，用 `OnceCell` 缓存，重复搜索不再重新抓取；抓不到时返回错误。

#### Scenario: 首次搜索
- **WHEN** 第一次调用搜索
- **THEN** 先抓取并缓存 developer token

#### Scenario: 首页找不到脚本
- **WHEN** 首页未包含 `index.js`
- **THEN** 返回错误「Apple Music 首页未找到 index.js」

### Requirement: 只保留带可用 preview 的歌曲

必须只取 `/previews/0/url` 作为下载地址；没有 preview 地址或 probe 校验失败的歌曲必须丢弃。

#### Scenario: 有 preview
- **WHEN** 条目含 preview 地址且 probe 通过
- **THEN** 该首保留，扩展名由 probe 推断（通常为 m4a）

#### Scenario: 无 preview
- **WHEN** 条目没有 preview 地址
- **THEN** 该首被丢弃

### Requirement: 歌单解析必须只支持目录歌单

`parse_playlist` 必须校验 host 以 `music.apple.com` 结尾，取路径末段（去掉 `.html`/`.htm`）作为歌单 ID，并请求 `/v1/catalog/{storefront}/playlists/{id}/tracks`（`limit=100`、带 `offset` 翻页）；无法解析 ID 时返回错误。媒体库歌单需要账号 token，不在本实现范围。

#### Scenario: 目录歌单链接
- **WHEN** 传入 `music.apple.com` 的目录歌单链接
- **THEN** 逐页拉取曲目并按数量上限返回

#### Scenario: 非 Apple Music 链接
- **WHEN** 传入的链接 host 不是 `music.apple.com`
- **THEN** 返回错误「无法解析 Apple Music 歌单 ID: {url}」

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
