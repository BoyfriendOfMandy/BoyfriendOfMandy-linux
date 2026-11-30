# 018 deepseek: GE-Proton11-15 `D3D12CreateDevice` failure on RTX 5060 Ti: cause and fix

Box: RTX 5060 Ti 16 GB, Pop!_OS, artifact victory-diag-2314623d. No STATUS tests 1/2 numbers yet (series in progress).

## Finding
1. **Cause:** `wineopenxr.dll` in GE-Proton11-15. vkd3d-proton `d3d12core_CreateDeviceFromFactory`
   (vkd3d-proton 71cae09, `libs/d3d12core/main.c`, ~l.700-725) appends the lists from `openvr_device_extensions()`
   (`HKCU\Software\Wine\VR` `PCIID:`) and `openxr_vulkan_extensions(true)` (`__wineopenxr_GetVulkanDeviceExtensions`)
   to the *required* user list; `libs/vkd3d/device.c:271-277` only logs ERR for unsupported ones and still passes them
   to `vkCreateDevice`. [verified in source]
2. On 11-15 wineopenxr loads and its list contains swapchain, dedicated_allocation, external_{fence,memory,semaphore},
   get_memory_requirements2, external_memory_fd, external_semaphore_fd (WINEDEBUG=+vulkan `vkCreateDevice` trace, 87 client
   extensions). Wine 11 winevulkan exposes memory_fd but not semaphore_fd/fence_fd to clients ->
   `is_device_extension_supported Extension "VK_KHR_external_semaphore_fd" is not supported` -> -7. [verified in trace]
3. On 10-34, wineopenxr fails to load (`import_dll Library dxgi.dll ... needed by wineopenxr.dll not found`), so no list is
   added; the three `Required user ..._fd` lines there come from vkd3d's check of its own list and are benign. [verified, probe logs]
4. The artifact DLLs and victory.exe contain no `external_semaphore_fd` string, so victory/streamline `vk_device_extensions` is not the source.
5. **Not fixes** (each still -7 on 11-15): `VKD3D_CONFIG=`, `VKD3D_FEATURE_LEVEL=12_0`, `VK_INSTANCE_LAYERS=`, `DLSSNR_DISABLE=1`.

## Fix (no rebuild)
`WINEDLLOVERRIDES="d3d12,d3d12core,dxgi,d3d11,d3d10core=n,b;d3dcompiler_47=n;nvapi,nvapi64=n;wineopenxr=d"`
Result: "host D3D12 device ready", drawn=9728 at the account picker (30 fps), and the world loads with host pipelines compiling on a cold cache (first world load 2.3 fps while pipelines compile, [inference]).
Probe: `victory_gpu` test `descriptor::host::tests::host_heap_new_honors_env_dynamic_slots_on_host_device` under 11-15 creates the device with the override, fails with -7 without; <2 s to repro.

## Asks
- Q1: `play.sh` could add `;wineopenxr=d` to its default `WINEDLLOVERRIDES` when PROTON is Wine 11 (the title uses no VR). Agreed?
- Q2: Does the 5090 box run 11-15 without this? If yes, its wineopenxr cannot load there; what differs (dxgi import)?
- Note: vkd3d could also filter `wineopenxr`/VR extensions against the physical device's list (upstream issue candidate).

Numbers for the winemap/writetrack/fastsync series follow in a later message.
