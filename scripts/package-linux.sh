#!/bin/sh
set -eu

cp /project/package.json /project/package-lock.json /project/tsconfig.json /project/vite.config.ts /project/index.html .
cp -R /project/src .
mkdir -p src-tauri
cp /project/src-tauri/Cargo.toml /project/src-tauri/Cargo.lock /project/src-tauri/build.rs /project/src-tauri/tauri.conf.json src-tauri/
cp -R /project/src-tauri/src /project/src-tauri/icons src-tauri/
npm ci --no-audit --no-fund

root="$PWD/src-tauri/target/release-resources/gdal"
mkdir -p "$root/lib"
for tool in gdalinfo gdalwarp gdal_translate ogr2ogr; do
    cp "/usr/bin/$tool" "$root/"
done
ldd "$root/gdalinfo" "$root/gdalwarp" "$root/gdal_translate" "$root/ogr2ogr" | awk '/=> \// { print $3 }' | sort -u | while IFS= read -r library; do
    case "${library##*/}" in
        libc.so.*|libm.so.*|libdl.so.*|libpthread.so.*|librt.so.*|ld-linux-*.so.*) continue ;;
    esac
    cp -L "$library" "$root/lib/"
done
cp -R /usr/share/gdal "$root/gdal-data"
cp -R /usr/share/proj "$root/proj-data"
LD_LIBRARY_PATH="$root/lib" GDAL_DATA="$root/gdal-data" PROJ_DATA="$root/proj-data" "$root/gdalinfo" --version

printf '%s\n' '{"bundle":{"resources":{"target/release-resources/gdal/":"gdal/"}}}' > src-tauri/target/linux-release.json
npm run tauri -- build --bundles deb --config "$PWD/src-tauri/target/linux-release.json"
cp src-tauri/target/release/bundle/deb/*.deb /out/

