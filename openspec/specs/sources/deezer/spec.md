# sources/deezer Specification

## Purpose
Deezer 音源（`DeezerMusicClient`）：匿名态下通过 gw-light 接口取得 checkForm，只取 30 秒 preview 直链；歌单解析要求 deezer.com 域名。依据 `src-tauri/src/sources/deezer.rs`。

## Requirements

### Requirement: 搜索必须走 Deezer 公共搜索接口

搜索必须请求 `api.deezer.com/search/track`，数量参数取 `ctx.limit.clamp(1, 100)`。

#### Scenario: 关键词搜索
- **WHEN** 以关键词调用 `search`
- **THEN** 请求 `api.deezer.com/search/track` 并按数量参数取回条目

### Requirement: 必须通过 gw-light 获取匿名会话参数

必须请求 `www.deezer.com/ajax/gw-light.php` 的 `getUserData` 取得 `checkForm` 与 `license_token` 并缓存；匿名态下 `license_token` 通常为空，此时只能取 preview。

#### Scenario: 匿名态
- **WHEN** `license_token` 为空
- **THEN** 只使用 preview 地址，不尝试全曲接口

### Requirement: 只保留 preview 可用的歌曲

必须从曲目详情中取 preview 直链，用 `http::probe` 校验且扩展名必须在音频白名单内，否则丢弃；部分地区曲目会返回 fallback id，需按 fallback id 重试一次。

#### Scenario: preview 可用
- **WHEN** preview 地址 probe 通过且扩展名合法
- **THEN** 该首保留

#### Scenario: fallback id
- **WHEN** 曲目详情给出 fallback id
- **THEN** 用 fallback id 再请求一次详情

### Requirement: 歌单解析必须校验域名

`parse_playlist` 必须在 host 以 `deezer.com` 结尾时才解析，歌单 ID 取路径末段（去掉 `.html`/`.htm`），并请求 `api.deezer.com/playlist/{id}`；host 不符时返回空列表。

#### Scenario: deezer 歌单链接
- **WHEN** 传入 `deezer.com` 的歌单链接
- **THEN** 解析歌单 ID 并拉取曲目

#### Scenario: 非 deezer 链接
- **WHEN** 传入的链接 host 不是 `deezer.com`
- **THEN** 返回空列表，不报错

### Requirement: 本音源不提供歌词

构建歌曲时不得设置 `song.lyric`。

#### Scenario: 搜索结果
- **WHEN** 返回歌曲
- **THEN** `lyric` 为空

### Requirement: 构建过程必须并发且保序

歌曲构建并发度必须为 5，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 5 构建并保持原始顺序
