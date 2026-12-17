# XzIsland CC 字幕伴侣 (`v2.1.0`)

1. 在 Chrome 的 `chrome://extensions` 或 Edge 的 `edge://extensions` 开启「开发者模式」，点击「加载已解压的扩展程序」，选择本目录 `browser-companion`（若已安装旧版，直接点击扩展卡片上的「重新加载」刷新图标即可）。
2. 在 XzIsland 设置中启用 CC 字幕桥接，开启 60 秒配对窗口。打开浏览器扩展弹窗，点击「一键自动配对」。若已超时，重新开启窗口即可。
3. 刷新或打开 YouTube / 哔哩哔哩视频并开启字幕。在扩展弹窗中按需开启「隐藏网页字幕」或关闭「显示第二行字幕」。

## 浏览器最小化与后台切标签页同步说明
- 扩展通过 MV3 主世界轻量钩子（`page_hook.js`）无侵入缓存播放器已拉取的字幕时间轴（YouTube `timedtext` / Bilibili `aisubtitle` 双语轨）。
- 当浏览器最小化或切换到其他标签页（`document.hidden === true`）时，扩展自动忽略已冻结的网页字幕 DOM，改为监听 `<video>` 音频播放管线的 `timeupdate` 事件按 `currentTime` 毫秒级查表推送当前台词，彻底解决后台卡死在上一句字幕的问题。
- 所有字幕数据仅发往本机 `127.0.0.1`，不新增任何联网或额外扩展权限。
