# Agent DAW

Agent 通过 Python 创建、检查和修改工程。GPUI Kit 客户端供人审阅已保存的工程和试听文件。整个创作流程可以在无窗口环境下运行。

平台提供时间、事件、素材、混音、观测和版本工具。乐理、曲式、配器与审美决策由调用方掌握。工程和轨道的 `metadata` 可携带 Agent 自定义的 JSON 结构。平台不解释其中的含义。

## 快速开始

使用 Rust 1.100.1、uv 和 Python 3.14。在仓库根目录执行。

```sh
uv sync --locked
uv run --locked python tools/dev.py demo
uv run --locked python tools/dev.py review --sf2 /path/to/bank.sf2
```

第一条示例命令生成 `target/demo/session.daw.json` 和 `session.mid`。第二条重新生成示例，并用外部 SF2 音色库渲染 `mix.wav`、打开审阅窗口。省略 `--sf2` 时可单独查看时间轴。示例脚本在 [examples/session.py](examples/session.py)。

打开已有工程和试听文件可用以下命令，最后的 WAV 参数可选。

```sh
cargo run --locked -p daw-viewer -- song.daw.json mix.wav
```

### 在 Viewer 里定位试听

附带 WAV 后，顶栏显示当前时间和音频总长，波形来自实际试听文件。点击波形、进度条、刻度尺或任意音轨的时间区域即可跳转。按住拖动时暂停声音并预览位置，松手后恢复拖动前的播放状态。只有工程文件时也能移动定位线。

| 操作 | 快捷键 |
| --- | --- |
| 播放或暂停 | 空格 |
| 后退或前进 5 秒 | ← / → |
| 后退或前进 1 秒 | Shift + ← / → |
| 停止并回到起点 | Home 或 Reset |

审阅操作只影响本地播放位置。时间轴从零开始，附带的 WAV 应与工程起点对齐，单独导出的片段不会自动推断其工程偏移。

## 按段修改、试听和比较

在仓库根目录用 `uv sync --locked` 安装开发依赖。单独使用 Python 包时，音频分析依赖可通过 `agent-daw[analysis]` 安装。常规编辑与渲染不会导入分析库。[迭代计划](docs/plans/iteration.md)列出了已覆盖的场景和后续验收条件。

下面的例子使用已有工程的轨道 ID。命令会更新 `target/comparison/preview.wav` 和 `report.json`，省略 `--tracks` 可试听完整混音。选轨与整曲参考对比时，电平差包含未选声部的影响。

```sh
uv run --locked python examples/compare.py song.daw.json reference.wav --start 90 --end 110 --tracks cello violin
```

```python
import agent_daw as daw

with daw.local() as session:
    session.open("song.daw.json")
    draft = session.begin()
    clock = draft.time
    track = draft.track("cello")
    for note in track.notes(clock.seconds_to_ticks(90), clock.seconds_to_ticks(110)):
        note["velocity"] = max(1, note["velocity"] - 3)
    print(draft.diagnose()["issues"])
    print(draft.render("preview.wav", start=90, end=110))
    result = draft.compare_audio("reference.wav", "preview.wav", start=90, candidate_start=0)
    print(result["delta"]["integrated_lufs"])
    # 满意后再调用 draft.commit() 和 session.save("new.daw.json")
```

- `draft.time` 是当前速度表快照。修改速度或 PPQ 后重新取值。支持 `ticks_to_seconds`、`seconds_to_ticks` 和按四分音符计算的 `beats_to_ticks`。时间换回 tick 四舍五入。
- `track.midi_clip(id)` 取回已有片段。`track.notes(start, end, key_range=(48, 72))` 按工程绝对 tick 筛选起音，左闭右开，音高上下限均包含。返回可直接修改的原事件字典，其中 tick 保持片段相对时间。
- `clip.note(0, "C#4", 960, 90)` 接受数字或音名，C4 为 60。`clip.cc_curve(11, [(0, 40), (960, 110), (1920, 60)], resolution=24)` 在端点间线性插值，步长单位为 tick，保留原有事件。`transpose(12)` 移调，`shift(480)` 移动片段内全部事件，`scale_velocity(0.85)` 缩放音符力度并限制在 1 到 127。
- `diagnose()` 先执行工程格式校验。合法工程上的重叠、重复音、短于 10 毫秒的音、同刻 CC 冲突、零增益、旁路、缺少外部 SoundFont 和文件问题以结构化条目返回。无自动改写。只检查直接文件引用，映射中的嵌套采样仍由原生宿主加载验证。
- `render` 的 `start` 和 `end` 使用秒，按 48 kHz 四舍五入到帧，左闭右开，结束处最多到选中轨道含尾音的自然终点。传单个 `track` 或多个 `tracks`，未知或重复的 ID 会报错。选中轨道从头演算以保留控制器、延音和效果器状态，切点前的声音不计入报告。返回 `start_frame`、实际帧数、总线与各轨增益声像处理后的峰值、RMS 和超幅样本数。单轨超幅仅表示浮点信号超过 1，最终 WAV 是否削波以总线为准。
- `analyze(path, start=0, end=None, window=0.5, silence_db=-60)` 在 Python 客户端读取本地单声道或双声道音频，采样率至少 8 kHz。返回采样峰值、RMS、整体 LUFS、响度范围、左右声道相关性、侧声道与总 RMS 之比、分频段功率占比、逐窗电平与连续静音段。采样峰值不代表真峰值。静音及不适用的量返回 `None`，整体响度至少需要 400 毫秒，响度范围至少需要 3 秒。
- `compare_audio` 使用双方共同可用的时长，`delta` 是候选减参考。比较两个完整文件时起点默认相同。比较整曲与截取的试听时可指定 `candidate_start=0`。不自动对齐节拍或匹配响度。分析在内存中读取所选区间，长录音宜按段处理。

## 查找、试听和选用乐器

在 macOS 上用 Apple AUSampler 加载 GarageBand 和 Logic 共享库的 EXS。首次使用或修改原生代码后构建独立宿主。已安装对应钢琴包的机器可以按名称打开只读审阅窗口。

```sh
uv run --locked python tools/dev.py plugins
uv run --locked python tools/dev.py review --exs "Yamaha Grand Piano"
```

`demo --exs` 只生成 `target/demo-exs/` 下的工程和 WAV。参数也可以是完整文件路径。名称不唯一时列出候选路径，由调用方选择。用 `uv run --locked python examples/exs.py "Analog Dream Kit" --keys 36 38 42 46` 可指定试听键位。

```python
import agent_daw as daw

with daw.local() as session:
    result = session.scan_instruments("Yamaha Grand Piano", formats=["EXS"])
    print(result["failures"])
    piano, = result["instruments"]  # 示例要求唯一匹配
    print(session.describe_instrument(piano))
    print(session.audition(piano, "preview.wav", keys=[60, 64, 67]))
    with session.draft() as draft:
        track = draft.add_track(piano["name"])
        track.use_instrument(piano)
        track.midi().note(0, 60, 960, 90)
        print(draft.render("mix.wav"))
    session.save("song.daw.json")
```

- `scan_instruments(query="", roots=None, formats=None)` 返回 `instruments` 和 `failures`。按名称或包含路径的 ID 做不区分大小写的子串匹配。传入文件、目录或列表作为 `roots` 可替换默认文件搜索位置，空列表只查插件。按 `formats` 限定 EXS、SFZ、SF2、AudioUnit、VST3。只选文件格式可跳过插件扫描。每条结果包含 `id`、`name`、`format`，文件乐器还有 `path`。
- 默认扫描 `~/Music/{SFZ,SF2,SoundFonts}`、用户的 Audio Music Apps 采样器和音色库目录，以及 macOS 下的 GarageBand、Logic 采样器目录和系统 Banks。运行时可用 `DAW_INSTRUMENT_PATH` 追加文件搜索目录（macOS 用冒号分隔），`DAW_SF2` 指定额外 SoundFont。只扫描可信文件和插件。目录遍历不递归进入嵌套的符号链接目录。
- 发现 EXS 或 SFZ 只说明存在映射文件。`describe_instrument(item)` 会实际试载。EXS 返回引擎、路径和采样引用数，SFZ 返回区域及控制器等信息，插件返回参数。SF2 按预设枚举，检查时按 bank 和 program 重新匹配。插件缺失或音色包读取失败时检查 `failures`。
- `session.audition(item, path, keys=(60,), velocity=96, duration=960)` 在独立草稿中按顺序渲染指定键位，返回峰值、RMS、超幅数等，不修改会话、历史或当前草稿。试听与正式渲染都将覆盖指定的输出文件。鼓组和特殊奏法需选合适的键位及力度。没有自动降级或淘汰策略。
- 已知路径可直接用 `track.exs(path)`、`track.sfz(path)`、`track.sf2(path, bank=0, program=0)`。每轨可使用不同的 SoundFont，初始预设接受后续 MIDI bank select 和 program change。RustySynth 将 128–255 号 bank 映射到打击乐通道。没有指定乐器的 MIDI 轨继续使用渲染参数 `soundfont`。指定 SF2 并且没有插入插件时无需构建原生宿主。
- EXS 仅支持 macOS。每轨在独立宿主里直接加载到 AUSampler，工程保存绝对路径和旁路状态。原始采样必须保留在本机。部分复杂 EXS 会被系统拒绝、输出静音或表现不同。GarageBand 的整套效果链、Alchemy 预设与 Apple Loops 不在此查询范围内。

## 使用 SFZ 采样乐器

独立宿主内置 [sfizz 1.2.3](https://github.com/sfztools/sfizz/releases/tag/1.2.3)。首次构建需要 CMake、Ninja 和 C++20 编译器。解压外部音色包，保留映射文件、包含文件和采样的相对目录结构。

```sh
uv run --locked python tools/dev.py plugins
uv run --locked python tools/dev.py demo --sfz "/path/to/Piano.sfz"
uv run --locked python tools/dev.py review --sfz "/path/to/Piano.sfz"
```

[试听脚本](examples/sfz.py) 用四档力度演奏 MIDI 60，在 `target/demo-sfz/` 生成工程和混音。鼓组或窄音域乐器可改用 `uv run --locked python examples/sfz.py "/path/to/Drums.sfz" --key 36`。

```python
import agent_daw as daw

with daw.local() as session:
    path = "/path/to/Piano.sfz"
    info = session.describe_sfz(path)
    print(info["regions"], info["controllers"], info["unknown_opcodes"])
    with session.draft() as draft:
        piano = draft.add_track("Piano")
        piano.sfz(path)
        piano.midi().note(0, 60, 960, 92)
        print(draft.render("piano.wav"))
```

- 每轨独立实例，所有 MIDI 通道合并输入。支持音符、CC、弯音、程序切换和工程速度变化。依赖不同通道选择奏法的映射可能与原作者的播放器表现不同。可继续用 `track.insert(...)` 串接效果器。
- `describe_sfz` 返回区域、分组、预载采样数、映射声明的键位与控制器标签，以及未知操作码。标签可能为空。实际试听时还要检查输出电平。
- 工程仅保存绝对路径和旁路状态。请只加载可信音色。建议选 WAV 或 FLAC 采样。当前构建能读 Ogg Vorbis，不能直接解码实测的 Ogg Opus 钢琴包。缺失采样或解码错误可能在渲染时才暴露。

## 使用 AU 和 VST3 插件

安装 CMake、Ninja 和本机 C++20 编译工具链后运行以下命令。第一条命令从上游获取固定版本的 JUCE 和 sfizz 并校验 SHA-256，生成与 Rust runtime 并列的独立宿主。第二条仅用于 macOS，使用系统 DLSMusicDevice、AUDelay 和 AULowpass，无需另备 SF2。音频与工程写入 `target/demo-au/`。

```sh
uv run --locked python tools/dev.py plugins
uv run --locked python tools/dev.py review --au
```

Python 通过运行中的会话调用宿主。下面的示例用扫描结果选择 Apple 音源，配置延迟并捕获插件状态。

```python
import agent_daw as daw

with daw.local() as session:
    scan = session.scan_plugins()
    print(scan["failures"])
    au = {p["name"]: p["id"] for p in scan["plugins"] if p["format"] == "AudioUnit"}
    print(session.describe_plugin(au["AUDelay"])["parameters"])
    with session.draft() as draft:
        track = draft.add_track("Keys")
        track.instrument(au["DLSMusicDevice"])
        track.midi().note(0, 60, 960, 95)
        fx = track.insert(au["AUDelay"], parameters={"0": 0.25, "1": 0.125})
        fx["state"] = session.describe_plugin(fx, capture=True)["state"]
        track.rack["tail_seconds"] = 1.0
        print(draft.render("keys.wav"))
    session.save("keys.daw.json")
```

- VST3 使用相同接口。扫描系统默认位置，也可在主机启动前用 `DAW_VST3_PATH` 添加可信目录，多个目录用分号分隔。VST3 标识包含本机路径及插件类别 ID，迁移工程时需重新匹配。AU 标识里的空格是有效字符。使用 `DAW_PLUGIN_WORKER` 可指定独立宿主的可执行文件路径。
- `describe_plugin(id)` 或 `describe_plugin(slot)` 返回参数 ID、名称、规格化值、默认值、显示文本、单位、延迟和插件报告的尾音。参数键为字符串 ID，数值范围为 0 到 1。状态为插件自身序列化的 Base64 数据。恢复顺序为状态、显式参数。捕获的是按配置创建的实例，暂不保存播放过程中动态演化的内部状态。
- 每轨可设置一个乐器和顺序排列的效果器。乐器输出与原始 WAV 相加后经过插入链，最后应用增益和声像。未配置乐器的 MIDI 轨仍使用外部 SF2。效果器 `bypass=True` 跳过处理，乐器旁路会静音该轨 MIDI，保留 WAV。将 `track.rack["instrument"]` 设为 `None` 可恢复 SF2 路径。
- `tail_seconds` 在该轨原有结束时间之外追加尾音。默认值为零，MIDI 轨原有的一秒释放时间保留。检查结果的 `render_frames` 包含尾音。原生工程存储插件配置，标准 MIDI 文件只携带演奏事件。
- 仅扫描和加载可信来源的插件。每个 VST3 包单独探测，每条启用插件的轨道在独立进程中离线处理。进程隔离用于故障恢复，没有限制插件的文件或网络权限。扫描结果不保证每个条目都能实例化。缺失插件仍可打开工程，渲染时报告错误，已有成品保持不变。
- 当前处理主立体声总线，采用 48 kHz、512 帧分块及静态延迟补偿。仅支持同步加载的 AU 和 VST3。暂不支持 CLAP、AUv3 异步加载、插件窗口、侧链、宿主节拍同步、参数自动化或实时演奏。仅在 Apple Silicon macOS 实测。

## 从 Python 创作

先运行 `cargo build --locked -p daw-runtime`，然后用 `uv run --locked python` 执行脚本。可通过 `DAW_RUNTIME` 选择其他构建版本。

```python
import agent_daw as daw

with daw.local() as session:
    with session.draft() as draft:
        track = draft.add_track("Take 1", channel=0, id="t1")
        clip = track.midi(start=0)
        clip.program(0, 4)
        clip.note(tick=0, key=63, duration=960, velocity=90)
        clip.cc(240, 11, 92)
        clip.bend(480, -1024)
        print(draft.inspect())
    session.save("song.daw.json")
    session.export_midi("song.mid")
```

- `session.begin()` 创建独立草稿。可直接修改 `draft.project`，调用 `draft.commit()` 整体发布。`session.draft()` 在正常退出时自动提交，异常退出时丢弃修改。草稿渲染、导出产生的文件独立于历史。
- `session.snapshot()` 返回当前版本与工程。`undo()` 和 `redo()` 也推进版本号。过期提交会抛出 `DawError`，调用者自行决定如何合并。
- `session.import_midi("song.mid")` 返回替换工程的候选草稿。可先检查再提交。`session.open(...)` 直接加载原生工程，并保留撤销入口。
- `track.audio(path, start=960, frames=48000, offset_frames=0)` 引用 WAV 文件。工程保存绝对路径，请保留源文件。
- `draft.render("mix.wav", soundfont="bank.sf2")` 试听草稿。加上 `track="t1"` 导出单轨，返回峰值、RMS、超幅样本数。纯音频工程可省略音色库。正式版本使用相同的 `session.render(...)`。
- `session.request("schema")` 获取 Rust 导出的请求 JSON Schema。所有输出路径由调用者指定，已有目标文件会被替换。

## 连接常驻会话

macOS 和其他 Unix 系统可在当前用户专用的目录中启动主机。每个进程提供一个共享会话。只向可信本地客户端开放，该接口可读写主机用户有权访问的文件。

```sh
mkdir -m 700 -p target/private
cargo run --locked -p daw-runtime -- --socket "$PWD/target/private/session.sock"
```

另一进程使用 `with daw.connect("target/private/session.sock") as session:`。协议为每行一条 JSON，Local 和 Connected 共用同一套操作。退出前调用 `save` 持久化工程。结束进程后旧 socket 文件可能保留，重启时可以选新名称。

## 当前范围

- 时间单位为整数 tick，默认每四分音符 960 tick。速度表以每四分音符微秒数表示，起始值 500000。MIDI 通道和 Program 从 0 开始。音符、CC、Program、弯音时间相对片段起点。
- 原生 JSON 格式 v1 保存项目数据，历史只在会话内生效。标准 MIDI 支持 PPQ 格式 0/1 导入、格式 1 导出。导入按原轨和通道拆分，保留速度与轨名，忽略其余元事件及释放力度。同键重叠按先进先出配对。SysEx、触后等不支持的演奏事件会报错。MIDI 不保存 WAV、增益、声像、片段边界和自定义元数据。
- SF2 离线渲染使用 RustySynth，每轨独立实例。控制器响应取决于后端。MIDI 最后事件后留一秒尾音。WAV 输入支持 48 kHz 单声道与立体声 PCM 16/24/32 或 float32，输出 48 kHz 双声道 PCM16。轨道增益为线性倍率，声像范围为 -1 到 +1。
- 审阅窗口显示各轨音符相对音高、音频片段范围和播放头，提供播放、暂停、复位。WAV 由调用者配对，窗口读取打开时的文件快照。
- 当前未实现实时插件宿主、录音、总线路由、后台任务、在线追随会话或版本 A/B。参见 [后端验证计划](docs/plans/backends.md)。

模块和开发约定见 [MONOREPO.md](MONOREPO.md) 与 [AGENTS.md](AGENTS.md)。
