# sources/tidal Specification

## Purpose
TIDAL 音源（`TIDALMusicClient`）：使用硬编码匿名 token 访问 v1 搜索与歌单接口，匿名搜索接口固定 401 时静默返回空列表，只接受 BTS 清单，扩展名固定为 m4a，不提供歌词。依据 `src-tauri/src/sources/tidal.rs`。

## Requirements

### Requirement: 请求必须携带硬编码匿名 token

请求必须携带 `X-Tidal-Token` 头，值为硬编码的匿名 token，并固定 `countryCode` 与 `deviceType` 参数。

#### Scenario: 发起搜索
- **WHEN** 请求 `api.tidal.com/v1/search`
- **THEN** 请求头包含硬编码的 `X-Tidal-Token`

### Requirement: 搜索接口失败必须静默返回空列表

搜索接口请求失败时必须返回空列表而非错误，以适配匿名态固定 401 的情况。

#### Scenario: 匿名 401
- **WHEN** 搜索接口返回 401
- **THEN** 返回空列表，不报错

#### Scenario: 搜索成功
- **WHEN** 搜索接口返回结果
- **THEN** 解析 `/tracks/items` 并构建歌曲

### Requirement: 只接受 BTS 清单并固定扩展名

只接受 `manifestMimeType` 含 `vnd.tidal.bt` 的曲目，DASH/MPD 清单必须放弃；扩展名固定写为 `m4a`，并用 `http::probe` 校验。

#### Scenario: BTS 清单
- **WHEN** 曲目清单类型含 `vnd.tidal.bt`
- **THEN** 该首进入构建，`ext` 为 `m4a`

#### Scenario: DASH 清单
- **WHEN** 曲目清单类型不含 `vnd.tidal.bt`
- **THEN** 该首被放弃

### Requirement: 歌单解析必须按 ID 拉取曲目

`parse_playlist` 必须取链接末段作为歌单 ID，请求 `api.tidal.com/v1/playlists/{id}/items`（`limit=100`）取曲目。

#### Scenario: 歌单链接
- **WHEN** 传入 TIDAL 歌单链接
- **THEN** 取末段 ID 并拉取曲目

### Requirement: 本音源不提供歌词

构建歌曲时不得设置 `song.lyric`。

#### Scenario: 搜索结果
- **WHEN** 返回歌曲
- **THEN** `lyric` 为空

### Requirement: 构建过程必须并发且保序

搜索与歌单构建的并发度都必须为 3，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 3 构建并保持原始顺序
