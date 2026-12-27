# Grafana lives under /grafana/ on all the ports, included by perftracker.conf

set $grafana http://grafana:3000;
set $perftracker_access http://web:8000;

location = /grafana {
    return 302 /grafana/;
}

# The dashboard of the environment is a part of the one of the whole run now. Old jobs have links to it
location ~ ^/grafana/d/perf-env(/|$) {
    return 302 /grafana/d/perf-run$is_args$args;
}

# Everybody can view Grafana without a login of its own, so PerfTracker decides who may open it, by the same rule as for its
# own pages: everybody, or only the users who are signed in to PerfTracker, if its allow_anonymous is off
location = /grafana-access {
    internal;
    proxy_pass $perftracker_access/api/v1.0/0/project/;
    proxy_pass_request_body off;
    proxy_set_header Content-Length "";
    # It is for Grafana, for example the token of a script
    proxy_set_header Authorization "";
    proxy_set_header Host $http_host;
    proxy_set_header X-Forwarded-Proto $scheme;
}

location @grafana-refused {
    default_type text/plain;
    return 401 "Sign in to PerfTracker first, then open this page again\n";
}

location /grafana/ {
    auth_request /grafana-access;
    error_page 401 @grafana-refused;
    proxy_pass $grafana;

    # Grafana cannot keep a panel at the top of the page. The dashboards of performance tests give
    # their main chart the number 1000, and this stylesheet makes it sticky. It also moves the triangles
    # of the annotations to the top
    sub_filter '</head>' '<link rel="stylesheet" href="/grafana-sticky.css"></head>';

    # sub_filter cannot change a compressed page, so nginx compresses it instead of Grafana.
    # One proxy_set_header turns off all inherited ones, these are from perftracker.conf
    proxy_set_header Accept-Encoding "";
    proxy_set_header Host $http_host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    gzip on;
    gzip_types application/json;
}

location /grafana/public/ {
    proxy_pass $grafana;
}

location = /grafana-sticky.css {
    alias /etc/nginx/conf.d/grafana-sticky.css;
    types { text/css css; }
    add_header Cache-Control no-cache;
}

# Grafana Live
location /grafana/api/live/ {
    auth_request /grafana-access;
    error_page 401 @grafana-refused;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $http_host;
    proxy_pass $grafana;
}
