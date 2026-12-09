# source-registry Specification

## Purpose
音源注册表与分派：17 个音源的 id 与中文名、搜索与歌单解析的分派、数量裁剪、公共字段提取工具，以及各音源共享的实现约定（统一 HTTP 客户端、探测过滤、并发构建保序、署名注释）。依据 `src-tauri/src/sources/mod.rs`。

## Requirements

### Requirement: 注册表必须列出全部 17 个音源

`ALL_SOURCES` 必须包含 17 项 `Meta { id, cn }`，顺序为 AppleMusicClient、DeezerMusicClient、FiveSingMusicClient、JamendoMusicClient、JooxMusicClient、KuwoMusicClient、KugouMusicClient、MiguMusicClient、NeteaseMusicClient、QQMusicClient、QianqianMusicClient、QobuzMusicClient、SoundCloudMusicClient、StreetVoiceMusicClient、SodaMusicClient、SpotifyMusicClient、TIDALMusicClient。

#### Scenario: 查询注册表
- **WHEN** 读取 `ALL_SOURCES`
- **THEN** 得到上述 17 个 id 及其中文名，顺序固定

### Requirement: 搜索与歌单解析必须按 id 分派

`sources::search` 与 `sources::parse_playlist` 必须按 `source_id` 分派到对应音源模块；未注册的 id 必须分别返回错误「{中文名} 音源尚未移植」与「{中文名} 暂不支持歌单解析」。

#### Scenario: 已注册音源
- **WHEN** `source_id` 为注册表中的 id
- **THEN** 调用对应音源模块的 `search` 或 `parse_playlist`

#### Scenario: 未注册音源
- **WHEN** `source_id` 不在注册表中
- **THEN** 搜索返回「未知音源 音源尚未移植」，歌单返回「未知音源 暂不支持歌单解析」

### Requirement: 结果数量必须按模式裁剪

搜索结果必须在返回前截断到 `ctx.limit`；歌单结果必须截断到 `ctx.limit.saturating_mul(10)`；各音源的请求参数必须使用 `ctx.limit.clamp(1, 100)`。

#### Scenario: 搜索超出数量
- **WHEN** 音源返回数量多于 `ctx.limit`
- **THEN** 分派层截断到 `ctx.limit` 首

#### Scenario: 歌单数量
- **WHEN** `ctx.limit` 为 10
- **THEN** 歌单结果最多保留 100 首

#### Scenario: 请求参数数量
- **WHEN** `ctx.limit` 为 500
- **THEN** 音源请求参数中的数量为 100

### Requirement: 只返回可下载的歌曲

每个音源必须在构建单曲时用 `http::probe` 校验下载地址，只有 `probe.ok` 且 `probe.ext` 非空才保留；校验失败的单曲必须被静默丢弃，不得让整源失败。

#### Scenario: 探测通过
- **WHEN** 某首的下载地址探测成功且能识别扩展名
- **THEN** 该首进入结果

#### Scenario: 探测失败
- **WHEN** 某首的下载地址探测失败
- **THEN** 该首被丢弃，其余歌曲照常返回

### Requirement: 音源级错误必须冒泡、单首错误必须静默

音源整体失败时错误必须向上冒泡，由搜索命令写入该源的 `error`；单首构建失败不得影响其他歌曲。

#### Scenario: 音源整体失败
- **WHEN** 音源的搜索接口请求失败
- **THEN** `sources::search` 返回 Err

#### Scenario: 单首构建失败
- **WHEN** 某首在构建过程中返回错误
- **THEN** 该首被过滤掉，结果仍为 `Ok`

### Requirement: 构建过程必须并发并保持原始顺序

各音源必须并发构建歌曲（并发度 3 至 6 不等），并在汇总后按原始索引排序，保证结果顺序与音源返回顺序一致。

#### Scenario: 并发构建后保序
- **WHEN** 音源返回的条目并发构建完成顺序与原始顺序不同
- **THEN** 最终结果仍按原始顺序排列

### Requirement: 必须提供公共字段提取工具

必须提供 `field`、`str_field`、`i64_field` 与 `dl_headers`：`field` 按候选字段名依次查找且跳过 null；`str_field` 把字符串、数字、布尔统一转成字符串；`i64_field` 先按数值解析，失败时回退 `parse_duration_text`；`dl_headers` 复用 `http::headers`。

#### Scenario: 字段名大小写差异
- **WHEN** 候选字段名包含多种大小写写法
- **THEN** 返回第一个存在且非 null 的字段

#### Scenario: 数值字段为时长文本
- **WHEN** `i64_field` 拿到的值是 `03:45`
- **THEN** 按 `parse_duration_text` 解析为 225

### Requirement: 音源文件必须保留 musicdl 署名注释

每个音源文件头必须保留「移植自 musicdl …」「原作者 CharlesPikachu」与「PolyForm Noncommercial 1.0.0」注释，新增或修改音源文件时不得移除。

#### Scenario: 检查文件头
- **WHEN** 审阅 `src-tauri/src/sources/` 下的音源文件
- **THEN** 17 个文件的头部都含上述署名信息

### Requirement: 音源不得依赖用户登录态

音源的鉴权必须全部来自代码内抓取或硬编码常量，不得读取用户 cookie 或环境变量中的登录凭据。

#### Scenario: 匿名运行
- **WHEN** 在没有任何登录凭据的机器上运行搜索
- **THEN** 各音源不因缺少用户登录态而报错，只按各自接口的匿名限制返回结果或空列表
