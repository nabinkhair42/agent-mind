# One made-up computer. `run.sh build` puts the programs beside this file's copy first.
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends faketime git iproute2 iptables iputils-ping procps socat && rm -rf /var/lib/apt/lists/*
COPY agentmind computer iroh-relay /usr/local/bin/
# Stand-ins for the agents. Both only talk to the made-up sessions of `computer agents`.
RUN printf '#!/bin/sh\nexec computer claude "$@"\n' > /usr/local/bin/claude && printf '#!/bin/sh\nexec computer codex "$@"\n' > /usr/local/bin/codex \
    && chmod 755 /usr/local/bin/claude /usr/local/bin/codex
CMD ["sleep", "infinity"]
