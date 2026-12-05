# 图标来源

| 文件 | 说明 |
| --- | --- |
| `icon.svg` | 应用图标源文件：1024×1024，96 px 内缩、190 px 圆角磁贴 + 居中字形 |
| `tray-template.svg` | macOS 菜单栏模板图源文件（单色，仅 alpha 参与着色） |
| `icon.png` / `icon.icns` / `icon.ico` / `n*` / `Square*` / `StoreLogo.png` | 由 `npm run icons` 生成，请勿手工编辑 |
| `tray-template.png` | 44×44 菜单栏模板图，同样由 `npm run icons` 生成 |

修改图标时只改两个 SVG，然后执行：

```bash
npm run icons
```
