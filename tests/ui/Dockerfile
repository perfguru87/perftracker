# Runs the tests of the pages of the UI, see 'make test-ui'. The context is the root of the repository
FROM node:24-slim

WORKDIR /app/tests/ui
COPY tests/ui/package.json tests/ui/package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund

COPY tests/ui/ ./
COPY static/js/pt_new.js static/js/pt_guide.js static/js/pt_notify.js /app/static/js/
COPY static/css/pt_new.css /app/static/css/
COPY crates/perftracker-gear/templates/guide.html /app/crates/perftracker-gear/templates/

USER node
CMD ["npm", "test"]
