def load_config():
    return {"port": 8080}

def serve():
    cfg = load_config()
    return cfg["port"]

def route_request(path):
    if path == "/health":
        return "ok"
    return "missing"
