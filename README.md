# RCDisplay

RCDisplay is a lightweight Windows comic archive viewer.

## Supported formats

Archives:
- ZIP / CBZ
- RAR / CBR
- 7z / CB7

Folder browsing checks the extensions above. An archive with another extension can
still be opened directly with the file picker, drag and drop, or command line.

Images:
- JPG / JPEG
- PNG
- GIF
- BMP
- TIFF / TIF
- WebP
- AVIF

AVIF needs Microsoft's **HEIF Image Extensions** and **AV1 Video Extension**:

```powershell
winget install 9PMMSR1CGPWG
winget install 9MVZQVXJBQ9V
```

Installing Microsoft's **WebP Image Extensions** may make WebP decoding faster:

```powershell
winget install 9PG2DK419DRG
```

## Usage

Press `F1` in the application.
