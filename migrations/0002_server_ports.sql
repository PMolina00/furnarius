-- Every host port published for a server, so conflicts can be detected before Docker and shown in the API.
-- Rows disappear with their server through ON DELETE CASCADE (SQLx enables foreign keys on every connection).
-- UNIQUE (host_port, protocol) is the database backstop for the application check, which is stricter and
-- compares port numbers regardless of protocol.
CREATE TABLE server_ports (
    server_id INTEGER NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    host_port INTEGER NOT NULL CHECK (host_port BETWEEN 1 AND 65535),
    container_port INTEGER NOT NULL CHECK (container_port BETWEEN 1 AND 65535),
    protocol TEXT NOT NULL CHECK (protocol IN ('tcp', 'udp')),
    PRIMARY KEY (server_id, container_port, protocol),
    UNIQUE (host_port, protocol)
);
