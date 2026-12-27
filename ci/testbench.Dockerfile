# Java for Mojang's server and Python for benchmarks/servers.py. Puffkin needs neither.
FROM eclipse-temurin:25-jre-noble
RUN apt-get update && apt-get install -y --no-install-recommends python3 && rm -rf /var/lib/apt/lists/*
