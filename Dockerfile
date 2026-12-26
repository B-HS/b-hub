FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
# By default glibc keeps a heap for each of many threads and gives little of them back. After some heavy work at once, that alone
# comes close to the limit of the container. With these, large pieces go back to the system as soon as they are free.
ENV MALLOC_ARENA_MAX=2 MALLOC_MMAP_THRESHOLD_=262144 MALLOC_TRIM_THRESHOLD_=262144
COPY target/release/hub /hub
EXPOSE 9999
ENTRYPOINT ["/hub"]
