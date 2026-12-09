# sources/qobuz Specification

## Purpose
Qobuz 音源（`QobuzMusicClient`）：搜索与歌单走官方 api.json 并需要 app_id、request_ts 与 md5 签名，音频地址只经第三方代理 anandserver 获取，不提供歌词。依据 `src-tauri/src/sources/qobuz.rs`。

## Requirements

### Requirement: 官方接口请求必须携带签名参数

请求 `www.qobuz.com/api.json/0.2` 时必须携带 `app_id`、`request_ts` 与 `request_sig`；`request_sig` 为按规则计算的 md5，签名计算时排除这三个键自身。

#### Scenario: 发起搜索
- **WHEN** 请求 catalog 搜索接口
- **THEN** 查询串包含 `app_id`、`request_ts` 与 `request_sig`

### Requirement: 凭据必须从官网页面抓取并回退常量

必须从 `open.qobuz.com` 的页面脚本中用正则抓取 `app_id` 与 `app_secret`；抓取失败时使用硬编码的 `DEFAULT_APP_ID` 与 `DEFAULT_APP_SECRET`。

#### Scenario: 抓取成功
- **WHEN** 页面脚本中匹配到凭据
- **THEN** 使用抓取到的凭据

#### Scenario: 抓取失败
- **WHEN** 页面脚本中匹配不到凭据
- **THEN** 使用硬编码默认凭据

### Requirement: 音频地址必须经第三方代理获取并探测

音频地址必须通过 `qobuz.anandserver.cfd/api/stream/{id}` 获取，请求带硬编码的 `X-API-Key`，并用 `http::probe` 校验；官方 file/url 与 HKDF/AES-CTR 解密未移植。文件头注释提到 gdstudio 备选，代码中未见对应实现。

#### Scenario: 代理地址可用
- **WHEN** 代理返回的地址 probe 通过
- **THEN** 该首保留

#### Scenario: 代理地址不可用
- **WHEN** probe 失败
- **THEN** 该首被丢弃

### Requirement: 歌单解析必须使用签名请求

`parse_playlist` 必须解析歌单 ID 并以同样的签名规则请求 playlist 接口取曲目。

#### Scenario: 歌单链接
- **WHEN** 传入 Qobuz 歌单链接
- **THEN** 解析 ID 并以签名请求取回曲目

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
