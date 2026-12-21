# Windows 云主机 / RDP 会话启动说明

> 适用：Windows Server、云主机，或只通过 RDP 访问、没有可用 GPU 的 Windows 环境。

## 现象

双击 `rs-shell.exe` 后没有任何反应：不弹窗口、不报错，也没有安全提示；同一个文件在有正常显卡驱动的本地电脑上可以打开。

## 原因

rs-shell 的界面基于 `eframe/egui` 的 OpenGL 3.x 渲染。Windows 云主机的显示适配器或 RDP 会话只有系统自带的 OpenGL 1.1（GDI Generic）；创建 OpenGL 3.x 上下文失败时，窗口还没显示程序就退出了。release 版没有控制台窗口，所以看起来像“点了没反应”。

## 推荐做法：使用云主机兼容包

从 Release 下载带 `-cloud` 的 Windows 包：

```text
rs-shell-v<版本>-windows-x64-portable-cloud.zip
```

解压后**直接运行同目录下的 `rs-shell.exe`**。该包已把 Mesa3D（llvmpipe，CPU 软件 OpenGL）所需的 DLL 放在 `rs-shell.exe` 旁边：

```text
rs-shell/
├── rs-shell.exe
├── opengl32.dll
├── libgallium_wgl.dll
├── dxil.dll
└── README / CHANGELOG / LICENSE / 本说明
```

Windows 加载 DLL 时会优先查找程序所在目录，所以 `opengl32.dll` 会从应用目录加载，不会改动系统的 OpenGL。

不要把 `opengl32.dll` 放进 `C:\Windows\System32`；也不要把 DLL 单独留下而只拷贝 `rs-shell.exe`。

## 手动配置（也可以用于普通便携包）

1. 从 [pal1000/mesa-dist-win](https://github.com/pal1000/mesa-dist-win/releases) 下载 `mesa3d-<版本>-release-msvc.7z`（使用 **x64** 目录，不要用 x86）。
2. 将以下文件复制到 `rs-shell.exe` 所在目录（本说明按 Mesa 26.3.2 验证）：
   - `opengl32.dll`
   - `libgallium_wgl.dll`
   - `dxil.dll`
3. 重新运行 `rs-shell.exe`。

若仍提示缺少某个 DLL，可把 Mesa `x64` 目录里的其余 `.dll` 一并复制到同一目录；文件必须与 `rs-shell.exe` 位于同一文件夹。

## 启动失败时的诊断

新版在启动失败时会弹出错误窗口，并把原始错误写入：

```text
%APPDATA%\rs-shell\startup-error.log
```

如果日志里出现 OpenGL / GL context 相关错误，就按上面的方式使用 Mesa 兼容包。

## 说明与限制

- 软件渲染由 CPU 完成（llvmpipe）。SSH 终端和设置界面通常感觉不到差异；对 3D 性能敏感的场景仍应使用带 GPU 的机器。
- 该 `opengl32.dll` 只影响与它放在同一目录的程序，不会替换系统全局驱动。
- rs-shell 未签名。Windows Defender / 云盾等安全软件可能隔离它；如需长期使用，请将 rs-shell 目录加入信任或排除项，请勿直接关闭系统安全防护。

## Mesa3D 来源

- 版本：26.3.2（MSVC x64 release）
- 下载：<https://github.com/pal1000/mesa-dist-win/releases/tag/26.3.2>
- 压缩包：`mesa3d-26.3.2-release-msvc.7z`；SHA-256 `c84f03ab5732298821e9d72c9d459f5301a1f1a98ce9a195f0e5fabfc8056d08`
- Mesa 许可证与来源说明：<https://docs.mesa3d.org/license.html>

