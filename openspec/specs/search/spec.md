# search Specification

## Purpose
搜索命令契约：音源列表查询、多源并发搜索、歌单模式判定、每源超时与错误承载。搜索命令永不向调用方返回错误，单个音源失败只体现在该源的结果里。依据 `src-tauri/src/commands.rs:22-102`。

## Requirements

### Requirement: list_sources 必须返回全部注册音源

`list_sources` 必须遍历 `sources::ALL_SOURCES`，返回 `{id, cn}` 列表，顺序与注册表一致，字段以 camelCase 序列化。

#### Scenario: 查询音源列表
- **WHEN** 前端调用 `list_sources`
- **THEN** 返回全部 17 个音源的 `id` 与中文名，顺序与 `ALL_SOURCES` 相同

### Requirement: search 必须并发查询多个音源并按源返回结果

`search` 必须接收 camelCase 参数 `{sources, keyword, limit, mode}`，对每个音源并发发起查询，并返回 `{results: [{source, cn, songs, error}]}`；命令本身不得返回 Err。

#### Scenario: 多源并发搜索成功
- **WHEN** `sources` 含多个音源且都能返回结果
- **THEN** `results` 中每个音源各一项，`songs` 为该源结果、`error` 为 null

#### Scenario: 单个音源失败不影响其他音源
- **WHEN** 某个音源返回错误
- **THEN** 该源 `songs` 为空数组、`error` 为错误文本，其余音源结果照常返回

#### Scenario: 结果顺序与请求顺序一致
- **WHEN** `sources` 按给定顺序传入
- **THEN** `results` 的顺序与 `sources` 相同

### Requirement: 关键词与数量必须按约定规整

`keyword` 必须先 `trim()`；`limit` 必须取 `args.limit.max(1)`，后端不做上限裁剪。

#### Scenario: limit 为 0
- **WHEN** 调用方传入 `limit: 0`
- **THEN** 实际按 1 处理

#### Scenario: limit 超过 100
- **WHEN** 调用方传入 `limit: 500`
- **THEN** 后端按 500 传给音源层，不做裁剪

#### Scenario: 关键词首尾空白
- **WHEN** 关键词为 `"  周杰伦  "`
- **THEN** 实际查询使用 `"周杰伦"`

### Requirement: 歌单模式必须按 mode 判定

当 `mode` 含「歌单」或等于 `playlist` 时必须调用 `sources::parse_playlist`，否则调用 `sources::search`；两种模式都把 `keyword` 当作查询词或链接传入。

#### Scenario: 中文歌单模式
- **WHEN** `mode` 为 `"歌单"`
- **THEN** 走歌单解析分支

#### Scenario: 英文歌单模式
- **WHEN** `mode` 为 `"playlist"`
- **THEN** 走歌单解析分支

#### Scenario: 其他模式
- **WHEN** `mode` 为 `"search"` 或 `download`
- **THEN** 走关键词搜索分支

### Requirement: 每个音源必须有 90 秒超时

每个音源的查询必须包在 90 秒超时内；超时后该源 `songs` 为空、`error` 为「搜索超时（90 秒）」。

#### Scenario: 音源超过 90 秒未返回
- **WHEN** 某个音源的查询耗时超过 90 秒
- **THEN** 该源结果为 `songs: []`、`error: "搜索超时（90 秒）"`，其他音源不受影响

### Requirement: 结果中的中文名必须来自注册表

`cn` 必须取 `sources::display_name(id)`；未注册的 id 返回「未知音源」。

#### Scenario: 传入未注册的音源 id
- **WHEN** `sources` 含未在 `ALL_SOURCES` 中的 id
- **THEN** 该项 `cn` 为「未知音源」，`error` 为分派层返回的错误文本
