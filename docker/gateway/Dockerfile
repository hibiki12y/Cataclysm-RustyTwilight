FROM golang:1.27.5-bookworm@sha256:d545147393d9f53226bb60624f0f53a6173493c9d3eb456ec800e15b9152036e AS build
WORKDIR /src
COPY go.mod go.sum ./
RUN go mod download && go mod verify
COPY *.go ./
RUN go test -race -count=1 ./... && CGO_ENABLED=0 go build -mod=readonly -trimpath -o /gateway .

RUN set -eu; \
    mkdir /notices; \
    cp "$(go env GOROOT)/LICENSE" /notices/go.txt; \
    cp "$(go list -mod=readonly -m -f '{{.Dir}}' github.com/coder/websocket)/LICENSE.txt" /notices/websocket.txt

FROM scratch
COPY --from=build /gateway /gateway
COPY --from=build /notices /usr/share/doc/crt-gateway
USER 10002:10002
ENTRYPOINT ["/gateway"]
