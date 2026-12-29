# ModelTrace Studio

<p align="center">
  <img src="desktop/assets/icon_512.png" width="108" height="108" alt="ModelTrace Studio Icon" />
</p>

<p align="center">
  <strong>本地离线的 AI 模型被动指纹与降智诊断工具 · 2026 年度典藏签卡</strong>
</p>

<p align="center">
  <a href="https://github.com/hamflx/modeltrace-studio/releases">下载最新版本 (Releases)</a> ·
  <a href="#核心亮点">核心亮点</a> ·
  <a href="#2026-年度典藏签卡与-ota-热更新">年度签卡 OTA</a> ·
  <a href="#从源码构建">从源码构建</a> ·
  <a href="LICENSE">MIT License</a>
</p>

---

**ModelTrace Studio** 是一款基于 Rust 原生桌面客户端与四维统一被动指纹模型（4D Unified-NAP）打造的离线诊断工具。无需发送任何探测提示词、**绝不上传任何对话原文**，100% 本地纯 CPU 只读解析历史生成文本、思考遥测与工具调用稳定性，帮你精准定位暗中降智与静默路由切换。

<p align="center">
  <img src="promo/promo_01_workspace_light.png" alt="ModelTrace Studio 浅色工作台全景" width="100%" />
</p>

<p align="center">
  <img src="promo/promo_05_card_collection.png" alt="2026 岁末限定年度典藏签卡合集" width="100%" />
</p>

<details>
<summary>查看更多预览图（签卡揭晓页 / 深色黑曜金主题）</summary>

<p align="center">
  <img src="promo/promo_02_annual_card_reveal.png" alt="2026 年度典藏签卡揭晓页" width="100%" />
</p>
<p align="center">
  <img src="promo/promo_03_workspace_dark.png" alt="ModelTrace Studio 深色黑曜金工作台" width="100%" />
</p>

</details>

---

## 下载与使用

前往 **[GitHub Releases](https://github.com/hamflx/modeltrace-studio/releases)** 下载对应平台的单文件绿色便携版（开箱即用，无需安装运行时）：

- **Windows (x86_64)**：`modeltrace-studio-*-windows-x86_64.exe`（双击即运行）
- **macOS (Apple Silicon)**：`modeltrace-studio-*-macos-arm64.tar.gz`
- **Linux (x86_64)**：`modeltrace-studio-*-linux-x86_64.tar.gz`

默认自动只读扫描本地 `~/.codex` 会话记录（若未检测到本地数据，则自动进入内置演示模式）；也支持通过命令行传入自定义目录或 JSONL 文件：

```bash
modeltrace-studio path/to/sessions.jsonl
```

---

## 核心亮点

- **隐私优先 · 离线解析**：所有对话扫描、特征统计与模型推断均 100% 在本机完成，绝不向外部发送任何对话内容、仓库名或会话元数据；仅在启动时异步拉取一份公开的纯静态年度签卡规则 JSON（超时自动回退内置默认，亦可通过 `MODELTRACE_DISABLE_OTA=1` 完全关闭）。
- **2026 岁末限定年度典藏签卡**：默认展示本年度统计（支持一键切换至「全部记录」），加载完成后按全年真实降智轨迹为你解锁专属典藏签卡（`满血欧皇` / `稳字当头` / `有惊无险` / `逆风翻盘` / `渡劫飞升` / `蓄势待发`），支持随时重温与截图分享。
- **四层联动可视化诊断**：
  1. **每日降智概览热力图**：GitHub 提交图风格，悬浮查看当日偏离与模型推断，点击任意日期下钻筛选当日会话。
  2. **会话浏览器**：关键词搜索、状态筛选（高危降智 / 疑似偏移 / 健康）、按风险/时间/消息数排序、`↑↓` 键盘切换与亚帧级切换缓存。
  3. **会话分段降智曲线**：支持按文本段（~2k 字）/ 按日期趋势 / 按对话轮次切换，直观叠加单段偏离与持续漂移线（CUSUM），点击任意节点联动定位消息。
  4. **逐消息降智拆解**：提供每条消息的偏离评分、模型风格比对、闭类虚词正向/负向归因证据、思考占比与工具调用统计。
- **四维统一被动指纹模型（4D Unified-NAP）**：
  - 剔除领域行话与 Markdown 模板噪声，在中/英文闭类虚词及边界双字组空间进行正交投影（NAP），消除任务复杂度（`S/M/C`）、推理档位（`none/low/medium/high/xhigh/max`）与客户端形态差异。
  - 引入 `astra > sol > terra > luna` 能力层级方向性约束（同级/更强模型不误报降智）与多段共证防噪机制。
  - 零原文留存流式计数器（`StreamingTextCounter`），Python 与 Rust 双引擎数值逐位一致。

---

## 2026 年度典藏签卡与 OTA 热更新

卡片分档阈值与文案定义在 [config/annual-card-config.json](config/annual-card-config.json) 中，既完整内嵌于二进制作为离线兜底，也支持无感 OTA 热更新：

1. **零阻塞启动**：启动首帧直接读取本地缓存（若版本不低于内置）或内置默认配置，耗时 `< 1ms`。
2. **后台限时拉取**：在后台线程并发请求 GitHub Raw 与 jsDelivr 镜像，设置 **3 秒硬超时**（单次连接超时 `1.5s`、读取超时 `2.5s`、体积上限 `64 KiB`）并执行严格 Schema 校验；断网、超时或响应异常时静默保留内置/缓存配置，绝不卡死。
3. **环境变量控制**：
   - `MODELTRACE_CARD_CONFIG_URL`：自定义签卡配置 JSON 地址（用于内网或自定义镜像）。
   - `MODELTRACE_DISABLE_OTA=1`：完全禁用 OTA 网络请求，仅使用内置配置。

---

## 从源码构建

### 1. 桌面客户端（Rust `>= 1.85`, 2024 Edition）

仓库桌面端依赖已发布至 crates.io 的 [`wanxiang`](https://crates.io/crates/wanxiang) 核心图形库并内置预训练统计指纹库，无需外部私有依赖即可直接构建：

```bash
cd desktop

# 运行单元测试与引擎一致性校验
cargo test --release --lib --test engine_parity

# 编译单文件发布版（Windows 自动嵌入多分辨率图标与版本信息）
cargo build --release --bin modeltrace-studio

# 运行桌面端
./target/release/modeltrace-studio
```

### 2. Python 引擎与 CLI（`Python >= 3.10`, `numpy`）

```bash
# 运行单元测试
python -m unittest discover -s tests -v

# 探测端点支持的模型与推理档位
export PASSIVE_MT_API_KEY=sk-...
python -m passive_modeltrace probe-models \
  --base-url https://api.example.com \
  --models gpt-5.6-luna,gpt-5.6-sol,gpt-6-astra,gpt-6.1-sol,gpt-6.2-astra,gpt-6.3-astra \
  --out raw_runs/probe.json

# 采集正交统一考卷并拟合四维指纹库
python -m passive_modeltrace collect \
  --base-url https://api.example.com \
  --probe-file raw_runs/probe.json \
  --design compact30 \
  --out raw_runs/calibration_live.jsonl

python -m passive_modeltrace fit \
  --inputs raw_runs/calibration_live.jsonl \
  --out banks/unified_bank_v1.json \
  --nuisance-rank 8 \
  --eval

# 离线诊断单个文本或本地 Codex 线程
python -m passive_modeltrace detect --bank banks/unified_bank_v1.json --file report.md --expected-model gpt-6.3-astra
python -m passive_modeltrace audit-codex --bank banks/unified_bank_v1.json --thread-id <thread-id>
```

### 3. 嵌入式零隐私流式检测（Python API）

```python
from passive_modeltrace import UnifiedPassiveModel, StreamingPassiveDetector, CanonicalContext

bank = UnifiedPassiveModel.load("banks/unified_bank_v1.json")
detector = StreamingPassiveDetector(bank, window_chars=2400)
ctx = CanonicalContext(expected_model="gpt-6.3-astra", effort="high", complexity="S", client_family="chat_assistant")

for delta in sse_text_deltas:
    result = detector.feed_delta("account-a", delta, ctx=ctx)
    if result and result.status in ("drift_warning", "degraded_suspect"):
        print("ALERT:", result.to_dict())

result = detector.end_turn("account-a", ctx=ctx, output_tokens=320, reasoning_tokens=140)
```

---

## License

[MIT](LICENSE) © 2026 hamflx
