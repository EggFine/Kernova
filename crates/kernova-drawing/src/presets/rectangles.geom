# Rectangles, plain and with corners cut or rounded. A corner's size is a
# share of the shorter side.

shape rect flowChartProcess actionButtonBlank
path
  R 0,0,w,h

shape roundRect
adj adj=16667
c = ss * pin(0, adj, 5e4)/1e5
i = c * round
text i,i,w-i,h-i
drag c,0 : adj 0..5e4
path
  M 0,c A c,c,180,90 L w-c,0 A c,c,270,90 L w,h-c A c,c,0,90 L c,h A c,c,90,90 Z

shape round1Rect
adj adj=16667
c = ss * pin(0, adj, 5e4)/1e5
text 0,0,w-c*round,h
drag w-c,0 : adj 0..5e4
path
  M 0,0 L w-c,0 A c,c,270,90 L w,h 0,h Z

shape round2SameRect
adj adj1=16667 adj2=0
c = ss * pin(0, adj1, 5e4)/1e5
d = ss * pin(0, adj2, 5e4)/1e5
i = max(c, d) * round
text i,c*round,w-i,h-d*round
drag w-c,0 : adj1 0..5e4
drag d,h : adj2 0..5e4
path
  M c,0 L w-c,0 A c,c,270,90 L w,h-d A d,d,0,90 L d,h A d,d,90,90 L 0,c A c,c,180,90 Z

shape round2DiagRect
adj adj1=16667 adj2=0
c = ss * pin(0, adj1, 5e4)/1e5
d = ss * pin(0, adj2, 5e4)/1e5
i = max(c, d) * round
text i,i,w-i,h-i
drag c,0 : adj1 0..5e4
drag w-d,0 : adj2 0..5e4
path
  M c,0 L w-d,0 A d,d,270,90 L w,h-c A c,c,0,90 L d,h A d,d,90,90 L 0,c A c,c,180,90 Z

shape snipRoundRect
adj adj1=16667 adj2=16667
c = ss * pin(0, adj1, 5e4)/1e5
d = ss * pin(0, adj2, 5e4)/1e5
text c*round,c*round,w-d/2,h
drag c,0 : adj1 0..5e4
drag w-d,0 : adj2 0..5e4
path
  M c,0 L w-d,0 w,d w,h 0,h 0,c A c,c,180,90 Z

shape snip1Rect
adj adj=16667
c = ss * pin(0, adj, 5e4)/1e5
text 0,c/2,w-c/2,h
drag w-c,0 : adj 0..5e4
path
  M 0,0 L w-c,0 w,c w,h 0,h Z

shape snip2SameRect
adj adj1=16667 adj2=0
c = ss * pin(0, adj1, 5e4)/1e5
d = ss * pin(0, adj2, 5e4)/1e5
i = max(c, d)/2
text i,c/2,w-i,h-d/2
drag w-c,0 : adj1 0..5e4
drag w-d,h : adj2 0..5e4
site 0 w,cy
site 90 cx,h
site 180 0,cy
site 270 cx,0
path
  M c,0 L w-c,0 w,c w,h-d w-d,h d,h 0,h-d 0,c Z

shape snip2DiagRect
adj adj1=0 adj2=16667
c = ss * pin(0, adj1, 5e4)/1e5
d = ss * pin(0, adj2, 5e4)/1e5
i = max(c, d)/2
text i,i,w-i,h-i
drag c,0 : adj1 0..5e4
drag w-d,0 : adj2 0..5e4
site 0 w,cy
site 90 cx,h
site 180 0,cy
site 270 cx,0
path
  M c,0 L w-d,0 w,d w,h-c w-c,h d,h 0,h-d 0,c Z

shape plaque
adj adj=16667
c = ss * pin(0, adj, 5e4)/1e5
i = c * (1 - round)
text i,i,w-i,h-i
drag c,0 : adj 0..5e4
path
  M 0,c A c,c,90,-90 L w-c,0 A c,c,180,-90 L w,h-c A c,c,270,-90 L c,h A c,c,0,-90 Z

shape frame
adj adj1=12500
c = ss * pin(0, adj1, 5e4)/1e5
text c,c,w-c,h-c
drag c,0 : adj1 0..5e4
path
  R 0,0,w,h M c,c L c,h-c w-c,h-c w-c,c Z

shape bevel
adj adj=12500
c = ss * pin(0, adj, 5e4)/1e5
text c,c,w-c,h-c
drag c,0 : adj 0..5e4
site 0 w,cy
site 0 w-c,cy
site 90 cx,h
site 90 cx,h-c
site 180 0,cy
site 180 c,cy
site 270 cx,0
site 270 cx,c
path noline
  R c,c,w-c,h-c
path noline fill:lightenLess
  M 0,0 L w,0 w-c,c c,c Z
path noline fill:darkenLess
  M 0,h L c,h-c w-c,h-c w,h Z
path noline fill:lighten
  M 0,0 L c,c c,h-c 0,h Z
path noline fill:darken
  M w,0 L w,h w-c,h-c w-c,c Z
path fill:none
  R 0,0,w,h R c,c,w-c,h-c M 0,0 L c,c M 0,h L c,h-c M w,0 L w-c,c M w,h L w-c,h-c
