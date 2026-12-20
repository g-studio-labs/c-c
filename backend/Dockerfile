FROM golang:1.27-alpine AS builder
WORKDIR /app
COPY go.mod go.sum ./
RUN go mod download
COPY . .
RUN CGO_ENABLED=0 GOOS=linux go build -o backend ./cmd
# The search exam (command-and-control-693): run by hand with kubectl exec,
# read-only. See cmd/searchexam.
RUN CGO_ENABLED=0 GOOS=linux go build -o searchexam ./cmd/searchexam
# The S3 orphan media sweeper (command-and-control-4): dry-run by default.
RUN CGO_ENABLED=0 GOOS=linux go build -o mediasweep ./cmd/mediasweep

FROM alpine:3.21
RUN apk add --no-cache ca-certificates
WORKDIR /app
COPY --from=builder /app/backend .
COPY --from=builder /app/searchexam .
COPY --from=builder /app/mediasweep .
EXPOSE 8080
ENTRYPOINT ["./backend"]
