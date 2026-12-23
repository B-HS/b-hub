FROM gcr.io/distroless/cc-debian13:nonroot
COPY target/release/hub /hub
EXPOSE 9999
ENTRYPOINT ["/hub"]
