FROM node:24-bookworm@sha256:94e2ee3f505eff24c7ce2b866a6df9285f9652c42c9beefd1070ec3effc13e1f
ENV PLAYWRIGHT_BROWSERS_PATH=/ms-playwright
WORKDIR /opt/playwright
COPY ui/package.json ui/package-lock.json ./
RUN npm ci --ignore-scripts && npx playwright install --with-deps chromium
WORKDIR /work/ui
