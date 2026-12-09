# http-client Specification

## Purpose
共享 HTTP 客户端与请求辅助：两套 reqwest 客户端的配置、请求方法、容错 JSON 解析、查询串构造与请求头注入。所有网络请求必须经由本模块，不得自建客户端。依据 `src-tauri/src/http.rs:9-145`。

## Requirements

### Requirement: 必须提供两套全局共享客户端

`CLIENT` 必须配置 Chrome 134 Windows UA、启用 cookie store、连接超时 10 秒、总超时 25 秒、重定向上限 10；`DOWNLOAD_CLIENT` 必须使用同一 UA、连接超时 10 秒、总超时 900 秒、重定向上限 10，且不启用 cookie store。两者都是 `Lazy` 单例，代码不得显式配置代理。

#### Scenario: 搜索类请求
- **WHEN** 音源发起搜索或详情请求
- **THEN** 使用 `CLIENT`，请求携带固定 UA 并可复用 cookie

#### Scenario: 下载类请求
- **WHEN** 下载音频或更新包
- **THEN** 使用 `DOWNLOAD_CLIENT`，总超时为 900 秒

### Requirement: 请求方法必须按约定校验状态码

`get` 必须返回响应且不校验状态码；`get_text` 与 `post_form` 必须先读取响应体再判断状态码，非 2xx 时返回错误「HTTP {状态码} <= {url}」；`get_json` 与 `post_json` 必须在取文本后做容错 JSON 解析。

#### Scenario: get 不校验状态码
- **WHEN** 调用 `get` 且响应为 404
- **THEN** 返回响应对象，由调用方自行判断

#### Scenario: get_text 遇到非 2xx
- **WHEN** 调用 `get_text` 且响应为 500
- **THEN** 返回错误，文本包含状态码与请求地址

### Requirement: JSON 解析必须容忍包裹与轻微非法格式

`parse_json_lenient` 必须先去除 BOM 与首尾空白；空响应返回错误「empty response」；直接解析失败时依次尝试截取首个 `{` 到末个 `}`、首个 `[` 到末个 `]` 再解析；仍失败时返回错误「invalid json: {前 120 字符}…」。

#### Scenario: JSONP 包裹
- **WHEN** 响应体形如 `callback({"a":1})`
- **THEN** 解析成功并返回其中的 JSON 对象

#### Scenario: 空响应
- **WHEN** 响应体为空白
- **THEN** 返回错误「empty response」

#### Scenario: 完全无法解析
- **WHEN** 响应体不是 JSON 且不含可截取的括号对
- **THEN** 返回错误并附带前 120 个字符的样本

### Requirement: 查询串必须用 Qs 构造

`Qs` 必须提供 `new`、`append_pair`、`finish`，键值用 `url::form_urlencoded::byte_serialize` 编码；音源在 `async` 上下文中必须使用 `Qs` 而不是 `url::form_urlencoded::Serializer`（后者不是 `Send`，跨 `await` 会编译失败）。

#### Scenario: 构造查询串
- **WHEN** 依次 `append_pair("query", "周杰伦")` 与 `append_pair("limit", "10")` 后 `finish`
- **THEN** 得到以 `&` 连接、键值均已百分号编码的查询串

### Requirement: 请求头必须通过 headers 与 apply 注入

`headers(pairs)` 必须把键值对切片转成 `Headers`（`HashMap<String, String>`）；内部 `apply` 必须把 `Headers` 逐条加到请求上。

#### Scenario: 注入自定义头
- **WHEN** 音源传入 `headers(&[("Referer", "https://example.com")])`
- **THEN** 发出的请求携带该头

### Requirement: truncate 必须按字符截断并加省略号

`truncate` 必须在字符数不超过上限时原样返回，超过时取前 N 个字符并追加「…」。

#### Scenario: 超长文本
- **WHEN** 对 200 个字符的文本调用 `truncate(s, 120)`
- **THEN** 返回前 120 个字符加「…」
