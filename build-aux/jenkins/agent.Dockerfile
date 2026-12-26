FROM jenkins/inbound-agent:jdk21 AS agent
FROM rust:1.100.1-trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
    openjdk-21-jre-headless gcc-mingw-w64-x86-64-posix nsis zip unzip \
    && rustup target add x86_64-pc-windows-gnu \
    && useradd -m -u 1000 jenkins
RUN dpkg --add-architecture arm64 && apt-get update && apt-get install -y --no-install-recommends \
    libx11-dev libxtst-dev libxkbcommon-dev libwayland-dev gcc-aarch64-linux-gnu libc6-dev-arm64-cross \
    libx11-dev:arm64 libxtst-dev:arm64 libxkbcommon-dev:arm64 libwayland-dev:arm64 \
    && rustup target add aarch64-unknown-linux-gnu
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
COPY --from=agent /usr/share/jenkins/agent.jar /opt/agent.jar
USER jenkins
WORKDIR /home/jenkins
ENV CARGO_HOME=/home/jenkins/.cargo CARGO_TARGET_DIR=/home/jenkins/target
CMD ["sh", "-ec", "until test -s /auth/agent; do sleep 2; done; exec java -jar /opt/agent.jar -url http://controller:8080/ -webSocket -name windows-cross -secret @/auth/agent -workDir /home/jenkins"]
