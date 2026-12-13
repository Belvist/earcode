FROM python:3.12-slim
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/firefox
RUN pip install --no-cache-dir playwright==1.62.0 && python -m playwright install --with-deps firefox
WORKDIR /app
RUN useradd -m testuser && chown testuser /app
USER testuser
ENV FIREFOX=1 EARAI_EXE=/app/earai
CMD ["python3","tests/devices.py"]
