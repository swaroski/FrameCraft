FROM rust:1.94-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p vf-app

FROM debian:trixie-slim
# mesa-vulkan-drivers draws 3D on the CPU when the container has no graphics card.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates ffmpeg mesa-vulkan-drivers libvulkan1 && rm -rf /var/lib/apt/lists/* \
 && useradd --create-home --uid 10001 video && install -d -o video /films /home/video/.cache/framecraft
COPY --from=build /src/target/release/video /usr/local/bin/video
USER video
WORKDIR /films
VOLUME ["/films", "/home/video/.cache/framecraft"]
EXPOSE 7717 7718
ENTRYPOINT ["video"]
CMD ["serve", "/films", "--listen", "0.0.0.0:7717"]
