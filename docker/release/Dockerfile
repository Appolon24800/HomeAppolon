FROM nginx:1.27-alpine

ARG VERSION
ARG REVISION

LABEL org.opencontainers.image.title="HomeAppolon release assets" \
      org.opencontainers.image.description="Signed HomeAppolon APK releases and checksums" \
      org.opencontainers.image.source="https://github.com/Appolon24800/HomeAppolon" \
      org.opencontainers.image.version="$VERSION" \
      org.opencontainers.image.revision="$REVISION"

COPY dist/ /usr/share/nginx/html/
COPY docker/release/nginx.conf /etc/nginx/conf.d/default.conf

RUN printf '%s\n' \
      '<!doctype html>' \
      '<html lang="en"><head><meta charset="utf-8"><title>HomeAppolon releases</title></head>' \
      '<body><h1>HomeAppolon releases</h1>' \
      "<p><a href=\"HomeAppolon-${VERSION}.apk\">Download APK ${VERSION}</a></p>" \
      '<p><a href="SHA256SUMS.txt">SHA-256 checksums</a></p>' \
      '</body></html>' > /usr/share/nginx/html/index.html
