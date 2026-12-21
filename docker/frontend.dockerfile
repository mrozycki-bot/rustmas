FROM rust:1.90.0-alpine3.20 AS build-frontend
WORKDIR /build_rustmas
# The build tools only run while the image is built, so they are compiled without link time
# optimization, which needs a lot of memory for trunk.
RUN apk add musl-dev && apk add libressl-dev && apk add g++ \
	&& rustup target add wasm32-unknown-unknown \
	&& export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
	&& cargo install trunk --version 0.21.4 --locked \
	&& cargo install wasm-bindgen-cli --version 0.2.93 \
    && cargo install wasm-opt
COPY . .
RUN cd webui && trunk build --release --features visualizer,local

FROM nginx:mainline-alpine3.20 AS rustmas-frontend
WORKDIR /usr/share/nginx/html
RUN rm 50x.html
COPY --from=build-frontend /build_rustmas/webui/dist* .
