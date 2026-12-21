#!/usr/bin/env python3
"""Keep Android platform icons aligned with Conduit's Fluent Phone Link identity.

Run without arguments to regenerate, or --check in CI. No image services or raster art.
"""
from pathlib import Path
import argparse
import xml.etree.ElementTree as ET

NL = chr(10)


def render_mono(paths: list[str], adaptive: bool = False, mono: bool = False) -> str:
    size = 108 if adaptive else 24
    color = "#FF000000" if mono else "#FFFFFFFF"
    lines = [
        '<?xml version="1.0" encoding="utf-8"?>',
        '',
        '<vector xmlns:android="http://schemas.android.com/apk/res/android"',
        f'    android:width="{size}dp" android:height="{size}dp"',
        f'    android:viewportWidth="{size}" android:viewportHeight="{size}">',
    ]
    if adaptive:
        lines.append('    <group android:scaleX="2.35" android:scaleY="2.35" android:translateX="25.8" android:translateY="25.8">')
    for path in paths:
        lines.append(
            f'    <path android:pathData="{path}" android:fillColor="#00000000" '
            f'android:strokeColor="{color}" android:strokeWidth="1.8" '
            f'android:strokeLineCap="round" android:strokeLineJoin="round" />'
        )
    if adaptive:
        lines.append('    </group>')
    lines.append('</vector>')
    return NL.join(lines) + NL


def render_phone_link_color(tile: bool = False) -> str:
    """Full-color Microsoft Phone Link-inspired Fluent vector drawable (108dp adaptive / tile)."""
    lines = [
        '<?xml version="1.0" encoding="utf-8"?>',
        '',
        '<vector xmlns:android="http://schemas.android.com/apk/res/android"',
        '    xmlns:aapt="http://schemas.android.com/aapt"',
        '    android:width="108dp" android:height="108dp"',
        '    android:viewportWidth="108" android:viewportHeight="108">',
    ]
    if tile:
        lines.append(
            '    <path android:fillColor="#FFF4F9FF" '
            'android:pathData="M24,0H84C97.25,0 108,10.75 108,24V84C108,97.25 97.25,108 84,108H24C10.75,108 0,97.25 0,84V24C0,10.75 10.75,0 24,0Z" />'
        )
    lines.extend([
        '    <group android:scaleX="2.65" android:scaleY="2.65" android:translateX="22.2" android:translateY="22.2">',
        '        <path android:pathData="M8.3,3.2 H19.7 A2.1,2.1 0 0,1 21.8,5.3 V13.3 A2.1,2.1 0 0,1 19.7,15.4 H8.3 A2.1,2.1 0 0,1 6.2,13.3 V5.3 A2.1,2.1 0 0,1 8.3,3.2 Z">',
        '            <aapt:attr name="android:fillColor">',
        '                <gradient android:type="linear" android:startX="6.2" android:startY="3.2" android:endX="21.8" android:endY="15.4">',
        '                    <item android:color="#FF1D8AE8" android:offset="0.0" />',
        '                    <item android:color="#FF005FB8" android:offset="1.0" />',
        '                </gradient>',
        '            </aapt:attr>',
        '        </path>',
        '        <path android:pathData="M8.6,4.5 H19.4 A1.1,1.1 0 0,1 20.5,5.6 V13.0 A1.1,1.1 0 0,1 19.4,14.1 H8.6 A1.1,1.1 0 0,1 7.5,13.0 V5.6 A1.1,1.1 0 0,1 8.6,4.5 Z">',
        '            <aapt:attr name="android:fillColor">',
        '                <gradient android:type="linear" android:startX="7.5" android:startY="4.5" android:endX="20.5" android:endY="14.1">',
        '                    <item android:color="#FF4BC3FF" android:offset="0.0" />',
        '                    <item android:color="#FF0B74DA" android:offset="1.0" />',
        '                </gradient>',
        '            </aapt:attr>',
        '        </path>',
        '        <path android:fillColor="#24FFFFFF" android:pathData="M8.6,4.5 H15.2 L11.2,14.1 H8.6 A1.1,1.1 0 0,1 7.5,13.0 V5.6 A1.1,1.1 0 0,1 8.6,4.5 Z" />',
        '        <path android:fillColor="#FF0A5CA8" android:pathData="M5.7,15.8 H21.9 A1.1,1.1 0 0,1 23.0,16.9 A1.1,1.1 0 0,1 21.9,18.0 H5.7 A1.1,1.1 0 0,1 4.6,16.9 A1.1,1.1 0 0,1 5.7,15.8 Z" />',
        '        <path android:fillColor="#4000224A" android:pathData="M5.6,7.2 H11.4 A2.2,2.2 0 0,1 13.6,9.4 V19.6 A2.2,2.2 0 0,1 11.4,21.8 H5.6 A2.2,2.2 0 0,1 3.4,19.6 V9.4 A2.2,2.2 0 0,1 5.6,7.2 Z" />',
        '        <path android:pathData="M4.2,6.4 H10.2 A2.2,2.2 0 0,1 12.4,8.6 V19.0 A2.2,2.2 0 0,1 10.2,21.2 H4.2 A2.2,2.2 0 0,1 2.0,19.0 V8.6 A2.2,2.2 0 0,1 4.2,6.4 Z">',
        '            <aapt:attr name="android:fillColor">',
        '                <gradient android:type="linear" android:startX="2.0" android:startY="6.4" android:endX="12.4" android:endY="21.2">',
        '                    <item android:color="#FF62E7FF" android:offset="0.0" />',
        '                    <item android:color="#FF23B4F4" android:offset="0.52" />',
        '                    <item android:color="#FF0078D4" android:offset="1.0" />',
        '                </gradient>',
        '            </aapt:attr>',
        '        </path>',
        '        <path android:fillColor="#00000000" android:strokeColor="#55FFFFFF" android:strokeWidth="0.55" android:pathData="M4.25,6.8 H10.15 A1.85,1.85 0 0,1 12.0,8.65 V18.95 A1.85,1.85 0 0,1 10.15,20.8 H4.25 A1.85,1.85 0 0,1 2.4,18.95 V8.65 A1.85,1.85 0 0,1 4.25,6.8 Z" />',
        '        <path android:fillColor="#C8FFFFFF" android:pathData="M6.12,8.2 H8.28 A0.42,0.42 0 0,1 8.7,8.62 A0.42,0.42 0 0,1 8.28,9.05 H6.12 A0.42,0.42 0 0,1 5.7,8.62 A0.42,0.42 0 0,1 6.12,8.2 Z" />',
        '        <path android:fillColor="#EBFFFFFF" android:pathData="M5.67,19.1 H8.73 A0.47,0.47 0 0,1 9.2,19.57 A0.47,0.47 0 0,1 8.73,20.05 H5.67 A0.47,0.47 0 0,1 5.2,19.57 A0.47,0.47 0 0,1 5.67,19.1 Z" />',
        '    </group>',
        '</vector>',
    ])
    return NL.join(lines) + NL


def render_launcher_background() -> str:
    lines = [
        '<?xml version="1.0" encoding="utf-8"?>',
        '<shape xmlns:android="http://schemas.android.com/apk/res/android" android:shape="rectangle">',
        '    <gradient',
        '        android:angle="315"',
        '        android:startColor="#FFFFFFFF"',
        '        android:endColor="#FFE6F3FF"',
        '        android:type="linear" />',
        '</shape>',
    ]
    return NL.join(lines) + NL


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    source = root / 'windows/conduit-daemon/assets/conduit-mark.fragment.svg'
    fragment = ET.fromstring('<svg>' + source.read_text(encoding='utf-8') + '</svg>')
    paths = [node.attrib['d'] for node in fragment.findall('path')]
    if len(paths) != 2:
        raise SystemExit('Expected the two outlined Phone Link paths')
    drawable = root / 'android/app/src/main/res/drawable'
    files = {
        'ic_brand_sync.xml': render_mono(paths),
        'ic_stat_link.xml': render_mono(paths),
        'ic_launcher_foreground.xml': render_phone_link_color(tile=False),
        'ic_launcher_monochrome.xml': render_mono(paths, adaptive=True, mono=True),
        'ic_share_target.xml': render_phone_link_color(tile=True),
        'ic_launcher_background.xml': render_launcher_background(),
    }
    for name, expected in files.items():
        path = drawable / name
        if args.check:
            if not path.is_file() or path.read_text(encoding='utf-8') != expected:
                raise SystemExit(f'Android icon is stale: {name}; run {Path(__file__).name}')
        else:
            path.write_text(expected, encoding='utf-8', newline=NL)
    print('ANDROID_BRAND_GEOMETRY_MATCHES_DESKTOP')


if __name__ == '__main__':
    main()
