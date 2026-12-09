# sources/migu Specification

## Purpose
咪咕音乐音源（`MiguMusicClient`）：搜索走 `search_all.do` 并使用固定请求头，响应体可能加密需解密，音质按档位排序逐档探测并跳过加密音质，歌词优先 lyricUrl 再退 PC listen 接口，歌单支持多种链接形态。依据 `src-tauri/src/sources/migu.rs`。

## Requirements

### Requirement: 请求必须携带固定头与占位签名

请求必须携带固定的 UA、版本与渠道头，并带 `signature: "1"` 占位签名；不得依赖用户 cookie。

#### Scenario: 发起搜索
- **WHEN** 请求 `c.musicapp.migu.cn/v1.0/content/search_all.do`
- **THEN** 请求头包含固定 UA、版本、渠道与 `signature: "1"`

### Requirement: 加密响应体必须先解密

响应体若以 magic `0xab cd 01` 开头，必须按实现解密后再解析；解密失败时退回官方匿名兜底地址 `listenSong.do`（带硬编码 userId）。

#### Scenario: 加密响应
- **WHEN** 响应体以 magic 字节开头
- **THEN** 先解密再解析

#### Scenario: 解密失败
- **WHEN** 解密失败
- **THEN** 使用匿名兜底地址获取下载地址

### Requirement: 音质必须逐档探测并跳过加密音质

必须跳过 `Z3D` 加密音质；对候选音质排序后逐档 probe，取第一个可用地址；部分 128K 直链需统一改写为 320K 地址。

#### Scenario: 存在 Z3D 音质
- **WHEN** 候选音质为 `Z3D`
- **THEN** 该档被跳过

#### Scenario: 128K 直链
- **WHEN** 候选地址为 `/MP3_128_16_Stero/` 形式
- **THEN** 改写为 `/MP3_320_16_Stero/` 后再探测

### Requirement: 歌词必须优先 lyricUrl 再退 PC listen 接口

歌词必须先取条目中的 `lyricUrl`，取不到时改用 PC listen 接口的 `lrcUrl`。

#### Scenario: 条目带 lyricUrl
- **WHEN** 条目含 `lyricUrl`
- **THEN** `song.lyric` 取自该地址

#### Scenario: 无 lyricUrl
- **WHEN** 条目没有 `lyricUrl`
- **THEN** 改用 PC listen 接口的 `lrcUrl`

### Requirement: 歌单解析必须支持多种链接形态

`parse_playlist` 必须支持 `#/playlist?playlistId=`、`playlistId` 查询参数与路径末段三种形态解析歌单 ID，再请求 `app.c.nf.migu.cn/MIGUM3.0/resource/playlist/song/v2.0`（`pageSize=50`）取曲目。

#### Scenario: hash 形态链接
- **WHEN** 链接为 `#/playlist?playlistId=xxx`
- **THEN** 解析出 playlistId 并拉取曲目

#### Scenario: 查询参数或末段形态
- **WHEN** 链接以查询参数或路径末段给出 ID
- **THEN** 同样解析出歌单 ID

### Requirement: 构建过程必须并发且保序

歌曲构建并发度必须为 5，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 5 构建并保持原始顺序
