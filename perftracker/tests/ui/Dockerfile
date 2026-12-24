# Runs the tests of the new skin, see 'make test-ui'. The context is the root of the repository
FROM node:24-slim

WORKDIR /app/perftracker/tests/ui
COPY perftracker/tests/ui/package.json perftracker/tests/ui/package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund

COPY perftracker/tests/ui/ ./
COPY perftracker/static/js/pt_new.js /app/perftracker/static/js/

USER node
CMD ["npm", "test"]
