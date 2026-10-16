#ifndef VERO_ATS_HOST_H
#define VERO_ATS_HOST_H
struct bytes;
void host_init(void);
void *host_read(const char *, int);
int host_len(struct bytes *);
int host_get(struct bytes *, int);
void host_set(struct bytes *, int, int);
void host_free(struct bytes *);
void host_out(const char *);
void host_num(int);
void host_byte(int);
void host_error(const char *, int);
void host_done(int);
#endif
