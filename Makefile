DOCKER       ?= docker
COMPOSE      ?= docker compose
TEST_COMPOSE  = $(COMPOSE) -f docker-compose.test.yml

# Published port of a container, e.g. $(call port,nginx,80)
port = $$($(COMPOSE) port $(1) $(2) | head -n 1 | sed 's/.*://')

.DEFAULT_GOAL := help
.PHONY: help build run stop status logs urls test test-server test-ui tutorial

help: ## Show this help
	@echo "Usage: make <target>"
	@echo
	@awk -F ':.*## ' '/^[a-z-]+:.*## / { printf "  %-12s %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

build: .env ## Build the perftracker docker image
	$(COMPOSE) build

run: .env ## Build and start the whole stack in background, print its URLs
	$(COMPOSE) up -d --build
	@$(MAKE) --no-print-directory urls

stop: ## Stop the stack, the data is kept
	$(COMPOSE) down

status: ## Show state of the containers
	$(COMPOSE) ps -a

logs: ## Follow logs of the perftracker server
	$(COMPOSE) logs -f web

urls: ## Print URLs of the running stack
	@echo
	@echo "  PerfTracker UI    http://localhost:$(call port,nginx,80)/"
	@echo "  Admin panel       http://localhost:$(call port,nginx,80)/admin/  (admin, PERFTRACKER_ADMIN_PASSWORD in .env)"
	@echo "  Grafana           http://localhost:$(call port,nginx,3000)/  (no login to view; to change something: admin, GRAFANA_ADMIN_PASSWORD in .env)"
	@echo "                    http://localhost:$(call port,nginx,80)/grafana/  (the same)"
	@echo "  VictoriaMetrics   http://localhost:$(call port,victoriametrics,8428)/vmui/"
	@echo

test: test-ui test-server ## Run all tests in docker, does not affect the running stack

test-server: ## Run the tests of the server and the REST API, on PostgreSQL and on SQLite
	$(TEST_COMPOSE) build
	@$(TEST_COMPOSE) run --rm test; rc=$$?; $(TEST_COMPOSE) down; exit $$rc

test-ui: ## Run the tests of the pages of the UI
	$(DOCKER) build -f tests/ui/Dockerfile -t perftracker-test-ui .
	$(DOCKER) run --rm --network none perftracker-test-ui

tutorial: ## Update the pictures, contents and numbers of tutorial/README.md
	$(DOCKER) build -f tests/ui/Dockerfile -t perftracker-test-ui .
	$(DOCKER) run --rm --network none --user $$(id -u):$$(id -g) -v "$(CURDIR)/tutorial:/app/tutorial" perftracker-test-ui node tutorial.js

# Settings and random passwords, created once
.env:
	./compose/gen-env.sh
