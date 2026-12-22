FROM rust:1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d
RUN rustup component add rustfmt clippy
WORKDIR /work
