# sources/spotify Specification

## Purpose
Spotify 音源（`SpotifyMusicClient`）：以网页会话加自实现 TOTP 换取 accessToken 与 clientToken，走 pathfinder 搜索，只取 preview 音频；歌单解析未移植。依据 `src-tauri/src/sources/spotify.rs`。

## Requirements

### Requirement: 必须先换取访问令牌

必须从 Spotify 页面获取 `sp_t` cookie 与 `clientVersion`，用自实现的 TOTP（固定密钥与版本号）请求 `open.spotify.com/api/token` 取得 accessToken，再请求 `clienttoken.spotify.com/v1/clienttoken` 取得 clientToken。

#### Scenario: 换取令牌成功
- **WHEN** 页面提供 `sp_t` 与 `clientVersion` 且 TOTP 校验通过
- **THEN** 取得 accessToken 与 clientToken

#### Scenario: 换取令牌失败
- **WHEN** 页面缺少 `sp_t` 或 TOTP 校验失败
- **THEN** 返回错误，不发起搜索请求

### Requirement: 搜索必须走 pathfinder 接口

搜索必须以 POST 请求 `api-partner.spotify.com/pathfinder/v2/query`（searchDesktop 操作），并携带令牌。

#### Scenario: 关键词搜索
- **WHEN** 以关键词调用 `search`
- **THEN** 请求 pathfinder 搜索接口并解析返回曲目

### Requirement: 只保留带 preview 的歌曲

必须只取 `previews/audioPreviews` 中的 mp3 地址，并用 `http::probe` 校验，校验失败则丢弃。

#### Scenario: 有 preview
- **WHEN** 曲目提供 preview 地址且 probe 通过
- **THEN** 该首保留

#### Scenario: 无 preview
- **WHEN** 曲目没有 preview 地址
- **THEN** 该首被丢弃

### Requirement: 歌单解析必须明确返回未移植

`parse_playlist` 必须直接返回错误「Spotify 歌单解析未移植: {url}」。

#### Scenario: 传入歌单链接
- **WHEN** 调用 `parse_playlist`
- **THEN** 返回未移植错误，不发起请求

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
