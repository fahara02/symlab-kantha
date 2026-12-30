# Puts Node 22 on the PATH of the build container, fetching it once into /w/.cargo/node22.
if [ ! -x /w/.cargo/node22/bin/node ]; then
  mkdir -p /w/.cargo
  curl -fsSL https://nodejs.org/dist/v22.12.0/node-v22.12.0-linux-x64.tar.xz | tar -xJ -C /w/.cargo
  mv /w/.cargo/node-v22.12.0-linux-x64 /w/.cargo/node22
fi
export PATH=/w/.cargo/node22/bin:$PATH
