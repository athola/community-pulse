# Render Setup Guide

This guide walks through deploying Community Pulse to Render.

## Prerequisites

- GitHub repository with Community Pulse code
- Render account (free tier is sufficient)

---

## Phase 1: Deploy with Blueprint

### Step 1.1: Connect Repository

1. Go to [dashboard.render.com](https://dashboard.render.com)
2. Click **New** → **Blueprint**
3. Connect your GitHub account if not already connected
4. Select the `community-pulse` repository

### Step 1.2: Deploy Blueprint

1. Render will detect the `render.yaml` file
2. Review the services to be created:
   - **community-pulse**: Web service (FastAPI)
   - **community-pulse-db**: PostgreSQL database
3. Click **Apply**
4. Wait for deployment (~5 minutes)

### Step 1.3: Get Your URLs

After deployment:
- **API URL**: `https://community-pulse.onrender.com`
- **Health check**: `https://community-pulse.onrender.com/health`

---

## Phase 2: Configure GitHub Actions

### Step 2.1: Get Database External URL

1. In Render dashboard, go to **community-pulse-db**
2. Click **Connect** → **External Connection**
3. Copy the connection string

### Step 2.2: Add Repository Secret

1. Go to your GitHub repository → **Settings** → **Secrets and variables** → **Actions**
2. Click **New repository secret**
3. Name: `RENDER_DATABASE_URL`
4. Value: Paste the external connection string
5. Click **Add secret**

This enables the weekly database backup workflow.

---

## Phase 3: Frontend Configuration (Optional)

If deploying the frontend separately:

### Option A: Render Static Site

1. In Render dashboard, click **New** → **Static Site**
2. Connect your repository
3. Configure:
   - **Root Directory**: `frontend`
   - **Build Command**: `npm install && npx expo export -p web`
   - **Publish Directory**: `dist`
4. Add environment variable:
   - `EXPO_PUBLIC_API_URL` = `https://community-pulse.onrender.com`

### Option B: Local Development

For local development, set in `.env`:

```bash
EXPO_PUBLIC_API_URL=https://community-pulse.onrender.com
```

---

## Database Rotation (Every 90 Days)

Render free tier databases expire after 90 days. Follow this process:

### Automated Backups

Weekly backups run automatically via GitHub Actions (Monday 2 AM UTC).
Backups are stored as GitHub Releases with 90-day retention.

### Rotation Process

1. **Day 85**: Trigger manual backup via GitHub Actions
2. **Day 86**: Create new database on Render
3. **Day 87**: Restore backup to new database
   ```bash
   gunzip -c backup_file.sql.gz | psql <NEW_DATABASE_URL>
   ```
4. **Day 88**: Update `RENDER_DATABASE_URL` secret in GitHub
5. **Day 89**: Test the application
6. **Day 90**: Delete old database in Render dashboard

---

## Troubleshooting

### Build Failures

Check that `pyproject.toml` has all required dependencies:
```bash
uv sync --frozen
```

### Database Connection Issues

1. Verify `DATABASE_URL` is set in Render dashboard
2. Check the database status in Render
3. Ensure the database is not expired (90-day limit)

### Health Check Failures

The app health check is at `/health`. If it fails:
1. Check Render logs for startup errors
2. Verify all environment variables are set
3. Check database connectivity

---

## Environment Variables

| Variable | Description | Required |
|----------|-------------|----------|
| `DATABASE_URL` | PostgreSQL connection string | Yes (auto-set by blueprint) |
| `PYTHON_VERSION` | Python version | Yes (set to 3.12) |
| `PORT` | Server port | No (set by Render) |

---

## Useful Commands

```bash
# View logs
# Go to Render dashboard → community-pulse → Logs

# Trigger manual deploy
# Push to main branch, or use Render dashboard → Manual Deploy

# Run database backup
# GitHub Actions → Database Backup → Run workflow
```
