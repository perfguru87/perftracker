# Grafana lives under /grafana/ on all the ports, included by perftracker.conf

set $grafana http://grafana:3000;

location = /grafana {
    return 302 /grafana/;
}

location /grafana/ {
    proxy_pass $grafana;
}

# Grafana Live
location /grafana/api/live/ {
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $http_host;
    proxy_pass $grafana;
}
