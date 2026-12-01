# XeSS Frame Generation capability checkpoint

This standalone probe opens the Intel XeFG DX12 runtime and queries capability. It ran on MikeTest's RTX 5060 Ti with XeSS SDK 3.0.2, XeFG runtime 1.3.1, Shader Model 6.4, and one supported interpolation. The runtime returned success for context creation and property queries. A real swapchain integration and generated frames remain to be verified.

From a Visual Studio x64 developer shell, set `XESS_SDK` to the SDK root and run:

~~~powershell
cl /nologo /EHsc /std:c++17 /I"$env:XESS_SDK/inc" scripts/probe-xefg/probe.cpp dxgi.lib d3d12.lib
~~~

Run the resulting `probe.exe` with the absolute path to the SDK's signed `libxess_fg.dll`. The raw MikeTest receipt is in `evidence/intel-xefg/capability.json`.
