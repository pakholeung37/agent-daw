# 音频后端验证

## 已完成的离线宿主

通过 [JUCE 8.0.12](https://github.com/juce-framework/JUCE/tree/8.0.12) 的 juce_audio_processors_headless 接入 VST3 和 macOS Audio Unit。独立 worker 使用 C++20。JUCE 版本与哈希见 native/plugin-host/CMakeLists.txt。开发验证采用上游源码，目前没有发布二进制文件或决定产品许可。发行前须根据 [JUCE 许可说明](https://github.com/juce-framework/JUCE/blob/8.0.12/LICENSE.md) 评估 AGPLv3 或商业授权路径。

- Apple DLSMusicDevice、AUDelay、AULowpass 完成四轨渲染。DLS 的额外输出总线分配缓冲区，主立体声输出进入混音。
- JUCE 示例 AudioPluginDemo 和 GainPluginDemo 在开发构建中作为 VST3 测试插件，验证 MIDI、串联、旁路、跨块尾部和状态恢复。
- 通过进程退出、找不到宿主、插件缺失及类型错误验证原有输出和会话不受影响。测试方法见 AGENTS.md。
- 处理轨道使用临时浮点 PCM 文件，长工程要考虑磁盘空间。目前未针对第三方商业插件、非零延迟补偿和跨平台部署进行完整验收。

## 后续

1. 用已知延迟的真实插件对齐脉冲，补充变速拍点传输和自动化测试。
2. 评估 CLAP 宿主库，保留相同的轨道与状态边界。针对实时播放、总线和复杂路由评估 Tracktion Engine。
3. 增加扫描缓存、插件重新匹配、可取消渲染任务与版本对比。创作决策继续由 Agent 掌握。
