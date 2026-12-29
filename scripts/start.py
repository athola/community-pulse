#!/usr/bin/env python
"""Startup script for Render deployment (free tier).

This initializes the database schema and starts the FastAPI application server.
"""

import os
import sys
from pathlib import Path

# ============================================================================
# PYTHONPATH Configuration for Deployment Environments
# ============================================================================
# Add project root to Python path for module resolution.
# See pybackstock/scripts/start.py for detailed explanation of why this is
# necessary and not a hack.
# ============================================================================

project_root = Path(__file__).parent.parent
sys.path.insert(0, str(project_root))

print("=" * 50)
print("Starting Community Pulse Deployment")
print("=" * 50)

# Initialize database schema (if DATABASE_URL is configured)
database_url = os.environ.get("DATABASE_URL")
if database_url:
    print("Initializing database schema...")
    try:
        from sqlalchemy import create_engine

        from src.community_pulse.db.models import Base

        # Render uses postgres:// but SQLAlchemy 2.x requires postgresql://
        if database_url.startswith("postgres://"):
            database_url = database_url.replace("postgres://", "postgresql://", 1)
            os.environ["DATABASE_URL"] = database_url

        engine = create_engine(database_url, pool_pre_ping=True)
        Base.metadata.create_all(engine)
        engine.dispose()
        print("[OK] Database schema initialized successfully")
    except Exception as e:
        print(f"[WARNING] Database initialization skipped: {e}")
        print("    (This is OK if running without persistence)")
else:
    print("[INFO] DATABASE_URL not set - running in stateless mode")

print("Starting Uvicorn server...")
print("=" * 50)

# Start Uvicorn
port = os.environ.get("PORT", "8000")
os.execvp(
    "uvicorn",
    [
        "uvicorn",
        "community_pulse.api.app:app",
        "--host",
        "0.0.0.0",
        "--port",
        port,
        "--forwarded-allow-ips",
        "*",  # Trust forwarded headers from Render's proxy
    ],
)
